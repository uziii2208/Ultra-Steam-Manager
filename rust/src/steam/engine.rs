//! Steam CM session core: refresh-token logon, QR login, local account attach,
//! account switching/logout, presence updates and automatic reconnection.
//!
//! One CM session is active at a time. Session creation and teardown are
//! serialized through [`SteamEngine::session_gate`]; no method that acquires
//! the gate may call another method that acquires it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use steamkit::base::generated::steam_language::{EPersonaState, EResult};
use steamkit::error::SteamError;
use steamkit::steam::authentication::auth_session_details::AuthSessionDetails;
use steamkit::steam::handlers::steam_apps::callbacks::{License, LicenseListCallback};
use steamkit::steam::handlers::steam_friends::steam_friends::SteamFriends;
use steamkit::steam::handlers::steam_user::callbacks::{
    AccountInfoCallback, LoggedOnCallback, PlayingSessionStateCallback,
};
use steamkit::steam::handlers::steam_user::steam_user::{LogOnDetails, SteamUser};
use steamkit::steam::steam_client::callback_mgr::callback_mgr::SubscriptionId;
use steamkit::steam::steam_client::callbacks::{ConnectedCallback, DisconnectedCallback};
use steamkit::steam::steam_client::steam_client::SteamClient;
use steamkit::types::steam_id::SteamID;
use tokio::sync::{oneshot, watch, Mutex as AsyncMutex};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::models::{normalize_persona_state, AccountProfile, AUTH_MODE_LOCAL, AUTH_MODE_STEAMKIT};
use crate::services::local_steam::LocalSteam;
use crate::storage::{Storage, StorageError};

use super::credentials::GuardSession;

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

struct CmSession {
    client: Arc<SteamClient>,
    steam_user: Arc<SteamUser>,
    steam_friends: Arc<SteamFriends>,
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
    #[allow(dead_code)]
    owned_licenses: Vec<License>,
    /// Playing-session blocked flag consumed by the idling work in Plan 3.
    #[allow(dead_code)]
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
    session_gate: AsyncMutex<()>,
    qr_sessions: Mutex<HashMap<String, QrCtx>>,
    pub(crate) pending_guards: Mutex<HashMap<String, Arc<GuardSession>>>,
    state: Mutex<EngineState>,
    shutting_down: AtomicBool,
    reconnect_in_flight: AtomicBool,
    reconnect_epoch: AtomicU64,
}

impl SteamEngine {
    pub fn new(storage: Arc<Storage>, local_steam: Arc<LocalSteam>) -> Arc<Self> {
        Arc::new(Self {
            storage,
            local_steam,
            session_gate: AsyncMutex::new(()),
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

        if record.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            return self
                .select_local_account(Some(&record.steam_id))
                .await
                .map(Some);
        }

        let Some(refresh_token) = self.storage.decrypt_refresh_token(&record) else {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        };
        if refresh_token.trim().is_empty() {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        }

        let hint = record.to_profile();
        let profile = self
            .logon_with_refresh_token(&record.username, &refresh_token, Some(hint))
            .await?;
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
                if !anti_engine.storage.get_preferences().anti_away {
                    continue;
                }
                if let Some(active) = anti_engine.active_account() {
                    let _ =
                        anti_friends.set_persona_state(map_persona_state(&active.persona_state));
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
            Ok(saved) => Ok(saved),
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
        &self,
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
        Ok(saved)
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
}
