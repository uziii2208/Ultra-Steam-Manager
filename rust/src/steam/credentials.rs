//! Credentials login with interactive Steam Guard prompts.
//!
//! [`InteractiveGuardAuthenticator`] implements the vendored `IAuthenticator`
//! trait and surfaces each Steam Guard prompt through a `watch` channel so no
//! prompt is lost when it is raised before the caller starts waiting.
//! [`SteamEngine::login_with_credentials`] keeps the in-flight session in
//! `pending_guards` so [`SteamEngine::submit_guard_code`] can feed the next code
//! or observe the terminal result without ever storing refresh tokens outside
//! the engine/storage path.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use steamkit::base::generated::steam_language::EResult;
use steamkit::error::SteamError;
use steamkit::steam::authentication::auth_poll_result::AuthPollResult;
use steamkit::steam::authentication::auth_session_details::AuthSessionDetails;
use steamkit::steam::authentication::credentials_auth_session::CredentialsAuthSession;
use steamkit::steam::authentication::i_authenticator::IAuthenticator;
use steamkit::steam::steam_client::callback_mgr::callback_mgr::SubscriptionId;
use steamkit::steam::steam_client::callbacks::{ConnectedCallback, DisconnectedCallback};
use steamkit::steam::steam_client::steam_client::SteamClient;
use steamkit_protos::steam::EAuthSessionGuardType;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::models::AccountProfile;

use super::engine::{
    auth_result_from_steam_error, translate_auth_error, LoginResponse, SharedSender, SteamEngine,
    ENGINE_SHUTTING_DOWN_MESSAGE,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const DEVICE_CONFIRM_WAIT: Duration = Duration::from_secs(25);
const GUARD_SESSION_TTL: Duration = Duration::from_secs(10 * 60);

const CONNECT_ERROR_MESSAGE: &str = "Không thể kết nối tới Steam CM.";
const CONNECT_TIMEOUT_MESSAGE: &str = "Hết thời gian kết nối tới Steam CM.";
const AUTH_TIMEOUT_MESSAGE: &str = "Hết thời gian xác thực Steam.";
const INVALID_CREDENTIALS_MESSAGE: &str = "Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu Steam.";
const GUARD_NOT_FOUND_MESSAGE: &str = "Phiên xác thực Steam Guard không tồn tại hoặc đã hoàn tất.";
const EMPTY_CODE_MESSAGE: &str = "Vui lòng nhập mã Steam Guard.";
const PROVIDE_CODE_FAILED_MESSAGE: &str = "Không thể gửi mã Steam Guard.";
const DEVICE_CONFIRM_WAIT_HINT: &str = "Đang chờ xác nhận trên ứng dụng Steam Mobile...";

const DEVICE_CODE_HINT: &str = "Nhập mã Steam Guard 5 ký tự từ ứng dụng Steam Mobile.";
const DEVICE_CODE_INCORRECT_HINT: &str = "Mã Steam Guard không chính xác, vui lòng nhập mã mới.";
const DEVICE_CONFIRM_HINT: &str =
    "Chấp thuận đăng nhập trên Steam Mobile hoặc nhập mã Guard 5 ký tự.";

/// A Steam Guard prompt surfaced to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardPrompt {
    pub guard_kind: String,
    pub hint: Option<String>,
    pub sequence: u64,
}

struct GuardInner {
    guard_kind: String,
    code_tx: Option<oneshot::Sender<String>>,
    sequence: u64,
}

/// Interactive authenticator that relays Steam Guard prompts and waits for a
/// code supplied via [`InteractiveGuardAuthenticator::provide_code`].
pub struct InteractiveGuardAuthenticator {
    pending_id: String,
    username: String,
    state: Mutex<GuardInner>,
    prompt_tx: watch::Sender<Option<GuardPrompt>>,
    cancel: CancellationToken,
}

impl InteractiveGuardAuthenticator {
    pub fn new(username: String) -> Self {
        Self::with_cancel(username, CancellationToken::new())
    }

    pub fn with_cancel(username: String, cancel: CancellationToken) -> Self {
        let (prompt_tx, _) = watch::channel(None);
        Self {
            pending_id: random_hex_32(),
            username,
            state: Mutex::new(GuardInner {
                guard_kind: "device_code".to_string(),
                code_tx: None,
                sequence: 0,
            }),
            prompt_tx,
            cancel,
        }
    }

    pub fn pending_id(&self) -> &str {
        &self.pending_id
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn current_guard_kind(&self) -> String {
        self.lock_state().guard_kind.clone()
    }

    /// Sends `code` to the authenticator's current code waiter. Returns
    /// `false` when no code prompt is pending.
    pub fn provide_code(&self, code: String) -> bool {
        let sender = self.lock_state().code_tx.take();
        match sender {
            Some(sender) => sender.send(code).is_ok(),
            None => false,
        }
    }

    /// Subscribes to prompt updates. The receiver retains the latest prompt,
    /// so a prompt raised before the caller subscribes is visible via
    /// `borrow()`.
    pub fn subscribe_prompt(&self) -> watch::Receiver<Option<GuardPrompt>> {
        self.prompt_tx.subscribe()
    }

    fn lock_state(&self) -> MutexGuard<'_, GuardInner> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn publish_prompt(
        &self,
        guard_kind: &str,
        hint: Option<String>,
        code_tx: Option<oneshot::Sender<String>>,
    ) {
        let prompt = {
            let mut state = self.lock_state();
            state.guard_kind = guard_kind.to_string();
            state.code_tx = code_tx;
            state.sequence = state.sequence.saturating_add(1);
            GuardPrompt {
                guard_kind: guard_kind.to_string(),
                hint,
                sequence: state.sequence,
            }
        };
        let _ = self.prompt_tx.send_replace(Some(prompt));
    }

    async fn wait_for_code(&self, rx: oneshot::Receiver<String>) -> Result<String, SteamError> {
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(SteamError::Cancelled),
            result = rx => result.map_err(|_| SteamError::Cancelled),
        }
    }
}

#[async_trait]
impl IAuthenticator for InteractiveGuardAuthenticator {
    async fn get_device_code(
        &self,
        previous_code_was_incorrect: bool,
    ) -> Result<String, SteamError> {
        let hint = if previous_code_was_incorrect {
            DEVICE_CODE_INCORRECT_HINT
        } else {
            DEVICE_CODE_HINT
        };
        let (tx, rx) = oneshot::channel();
        self.publish_prompt("device_code", Some(hint.to_string()), Some(tx));
        self.wait_for_code(rx).await
    }

    async fn get_email_code(
        &self,
        email: &str,
        previous_code_was_incorrect: bool,
    ) -> Result<String, SteamError> {
        let hint = if previous_code_was_incorrect {
            format!("Mã email trước đó không đúng ({email}).")
        } else {
            email.to_string()
        };
        let (tx, rx) = oneshot::channel();
        self.publish_prompt("email_code", Some(hint), Some(tx));
        self.wait_for_code(rx).await
    }

    async fn accept_device_confirmation(&self) -> Result<bool, SteamError> {
        self.publish_prompt(
            "device_confirm",
            Some(DEVICE_CONFIRM_HINT.to_string()),
            None,
        );
        Ok(true)
    }
}

/// Abstraction over the vendored `CredentialsAuthSession` so the engine guard
/// flow can be exercised with a fake backend in unit tests.
#[async_trait]
trait GuardAuth: Send + Sync {
    async fn send_steam_guard_code(
        &self,
        code: &str,
        code_type: EAuthSessionGuardType,
    ) -> Result<(), SteamError>;

    async fn polling_wait_for_result(
        &self,
        cancellation: CancellationToken,
    ) -> Result<AuthPollResult, SteamError>;
}

struct CredentialsGuardAuth(Arc<CredentialsAuthSession>);

#[async_trait]
impl GuardAuth for CredentialsGuardAuth {
    async fn send_steam_guard_code(
        &self,
        code: &str,
        code_type: EAuthSessionGuardType,
    ) -> Result<(), SteamError> {
        self.0.send_steam_guard_code(code, code_type).await
    }

    async fn polling_wait_for_result(
        &self,
        cancellation: CancellationToken,
    ) -> Result<AuthPollResult, SteamError> {
        self.0.polling_wait_for_result(cancellation).await
    }
}

/// An in-flight credentials login waiting for Steam Guard completion.
pub(crate) struct GuardSession {
    pending_id: String,
    username: String,
    authenticator: Arc<InteractiveGuardAuthenticator>,
    auth_session: Arc<dyn GuardAuth>,
    client: Arc<SteamClient>,
    cancel: CancellationToken,
    pump_cancel: CancellationToken,
    pump_handle: Mutex<Option<JoinHandle<()>>>,
    poll_handle: Mutex<Option<JoinHandle<()>>>,
    completed_tx: watch::Sender<Option<Result<AccountProfile, String>>>,
    created_at: Instant,
}

impl GuardSession {
    fn is_expired(&self, now: Instant, ttl: Duration) -> bool {
        now.checked_duration_since(self.created_at)
            .is_some_and(|age| age >= ttl)
    }
}

/// Cancels, disconnects and aborts the background work of a guard session.
pub(crate) async fn dispose_guard_session(session: &GuardSession) {
    session.cancel.cancel();
    session.pump_cancel.cancel();
    let has_result = session.completed_tx.borrow().is_some();
    if !has_result {
        let _ = session
            .completed_tx
            .send_replace(Some(Err(GUARD_NOT_FOUND_MESSAGE.to_string())));
    }
    let pump = {
        let mut handle = session
            .pump_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        handle.take()
    };
    if let Some(handle) = pump {
        handle.abort();
    }
    let poll = {
        let mut handle = session
            .poll_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        handle.take()
    };
    if let Some(handle) = poll {
        handle.abort();
    }
    session.client.disconnect().await;
}

async fn finish_guard_poll(session: &GuardSession, outcome: Result<AccountProfile, String>) {
    let _ = session.completed_tx.send_replace(Some(outcome));
    session.pump_cancel.cancel();
    let pump = {
        let mut handle = session
            .pump_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        handle.take()
    };
    if let Some(handle) = pump {
        handle.abort();
    }
    session.client.disconnect().await;
}

async fn poll_guard_to_completion(
    engine: &Arc<SteamEngine>,
    session: &Arc<GuardSession>,
) -> Result<AccountProfile, String> {
    // Never log `poll_result.refresh_token`; it only travels straight into
    // `logon_for_guard` which persists it via Storage.
    let result = session
        .auth_session
        .polling_wait_for_result(session.cancel.clone())
        .await;
    match result {
        Ok(poll_result) => {
            let account_name = if poll_result.account_name.trim().is_empty() {
                session.username.clone()
            } else {
                poll_result.account_name.clone()
            };
            match engine
                .logon_for_guard(
                    &account_name,
                    &poll_result.refresh_token,
                    Some(&session.pending_id),
                    &session.cancel,
                )
                .await
            {
                Ok(account) => Ok(account),
                Err(err) => Err(err.to_string()),
            }
        }
        Err(err) => Err(map_steam_auth_error(&err)),
    }
}

fn lock_pending_guards(engine: &SteamEngine) -> MutexGuard<'_, HashMap<String, Arc<GuardSession>>> {
    engine
        .pending_guards
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn extract_auth_eresult(error: &SteamError) -> Option<EResult> {
    auth_result_from_steam_error(error)
}

fn map_steam_auth_error(error: &SteamError) -> String {
    match extract_auth_eresult(error) {
        Some(result) => translate_auth_error(result, &error.to_string()),
        None => error.to_string(),
    }
}

fn random_hex_32() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        static FALLBACK: AtomicU64 = AtomicU64::new(1);
        let seed = FALLBACK.fetch_add(1, Ordering::SeqCst);
        bytes[..8].copy_from_slice(&seed.to_le_bytes());
    }
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

async fn cleanup_ephemeral(
    client: Arc<SteamClient>,
    pump_cancel: &CancellationToken,
    pump_handle: Option<JoinHandle<()>>,
    subscriptions: Vec<SubscriptionId>,
) {
    pump_cancel.cancel();
    if let Some(handle) = pump_handle {
        handle.abort();
    }
    for id in subscriptions {
        client.unsubscribe(id);
    }
    client.disconnect().await;
}

enum WaitOutcome {
    Completed(Result<AccountProfile, String>),
    Prompt(GuardPrompt),
    Closed,
}

enum CompletionWait {
    Completed(Result<AccountProfile, String>),
    TimedOut,
    Closed,
}

enum SubmitWait {
    Outcome(WaitOutcome),
    TimedOut,
}

async fn wait_for_guard_completion(
    completed_rx: &mut watch::Receiver<Option<Result<AccountProfile, String>>>,
    wait: Duration,
) -> CompletionWait {
    let future = async {
        if let Some(result) = completed_rx.borrow().clone() {
            return CompletionWait::Completed(result);
        }
        match completed_rx.wait_for(|value| value.is_some()).await {
            Ok(value) => match (*value).clone() {
                Some(completed) => CompletionWait::Completed(completed),
                None => CompletionWait::Closed,
            },
            Err(_) => CompletionWait::Closed,
        }
    };
    match tokio::time::timeout(wait, future).await {
        Ok(outcome) => outcome,
        Err(_) => CompletionWait::TimedOut,
    }
}

async fn wait_for_login_event(
    completed_rx: &mut watch::Receiver<Option<Result<AccountProfile, String>>>,
    prompt_rx: &mut watch::Receiver<Option<GuardPrompt>>,
    wait: Duration,
) -> Result<WaitOutcome, ()> {
    let future = async {
        loop {
            if let Some(result) = completed_rx.borrow().clone() {
                return WaitOutcome::Completed(result);
            }
            if let Some(prompt) = prompt_rx.borrow().clone() {
                return WaitOutcome::Prompt(prompt);
            }
            tokio::select! {
                result = completed_rx.wait_for(|value| value.is_some()) => {
                    match result {
                        Ok(value) => {
                            if let Some(completed) = (*value).clone() {
                                return WaitOutcome::Completed(completed);
                            }
                        }
                        Err(_) => return WaitOutcome::Closed,
                    }
                }
                changed = prompt_rx.changed() => {
                    if changed.is_err() {
                        return WaitOutcome::Closed;
                    }
                }
            }
        }
    };
    tokio::time::timeout(wait, future).await.map_err(|_| ())
}

async fn wait_for_submit_outcome(
    completed_rx: &mut watch::Receiver<Option<Result<AccountProfile, String>>>,
    prompt_rx: &mut watch::Receiver<Option<GuardPrompt>>,
    previous_sequence: u64,
    wait: Duration,
) -> SubmitWait {
    let future = async {
        loop {
            if let Some(result) = completed_rx.borrow().clone() {
                return WaitOutcome::Completed(result);
            }
            if let Some(prompt) = prompt_rx.borrow().clone() {
                if prompt.sequence > previous_sequence {
                    return WaitOutcome::Prompt(prompt);
                }
            }
            tokio::select! {
                result = completed_rx.wait_for(|value| value.is_some()) => {
                    match result {
                        Ok(value) => {
                            if let Some(completed) = (*value).clone() {
                                return WaitOutcome::Completed(completed);
                            }
                        }
                        Err(_) => return WaitOutcome::Closed,
                    }
                }
                changed = prompt_rx.changed() => {
                    if changed.is_err() {
                        return WaitOutcome::Closed;
                    }
                }
            }
        }
    };
    match tokio::time::timeout(wait, future).await {
        Ok(outcome) => SubmitWait::Outcome(outcome),
        Err(_) => SubmitWait::TimedOut,
    }
}

impl SteamEngine {
    async fn remove_guard_session(self: &Arc<Self>, pending_id: &str) {
        let removed = {
            let mut guards = lock_pending_guards(self);
            guards.remove(pending_id)
        };
        if let Some(session) = removed {
            dispose_guard_session(&session).await;
        }
    }

    /// Cancels and disposes every pending credentials guard session.
    pub(crate) async fn dispose_all_guard_sessions(self: &Arc<Self>) {
        let sessions: Vec<Arc<GuardSession>> = {
            let mut guards = lock_pending_guards(self);
            guards.drain().map(|(_, session)| session).collect()
        };
        for session in sessions {
            dispose_guard_session(&session).await;
        }
    }

    /// Cancels and disposes every pending guard session except `keep_pending_id`.
    pub(crate) async fn dispose_other_guard_sessions(self: &Arc<Self>, keep_pending_id: &str) {
        let sessions: Vec<Arc<GuardSession>> = {
            let mut guards = lock_pending_guards(self);
            let keys: Vec<String> = guards
                .keys()
                .filter(|pending_id| pending_id.as_str() != keep_pending_id)
                .cloned()
                .collect();
            keys.into_iter()
                .filter_map(|pending_id| guards.remove(&pending_id))
                .collect()
        };
        for session in sessions {
            dispose_guard_session(&session).await;
        }
    }

    async fn reap_expired_guard_sessions_with_ttl(self: &Arc<Self>, ttl: Duration, now: Instant) {
        let expired: Vec<Arc<GuardSession>> = {
            let mut guards = lock_pending_guards(self);
            let keys: Vec<String> = guards
                .iter()
                .filter(|(_, session)| session.is_expired(now, ttl))
                .map(|(pending_id, _)| pending_id.clone())
                .collect();
            keys.into_iter()
                .filter_map(|pending_id| guards.remove(&pending_id))
                .collect()
        };
        for session in expired {
            dispose_guard_session(&session).await;
        }
    }

    async fn reap_expired_guard_sessions(self: &Arc<Self>) {
        self.reap_expired_guard_sessions_with_ttl(GUARD_SESSION_TTL, Instant::now())
            .await;
    }

    /// Cancels a pending Steam Guard login. Returns `true` if a live session
    /// was found and disposed.
    pub async fn cancel_guard_session(self: &Arc<Self>, pending_id: &str) -> bool {
        let trimmed = pending_id.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.reap_expired_guard_sessions().await;
        let removed = {
            let mut guards = lock_pending_guards(self);
            guards.remove(trimmed)
        };
        match removed {
            Some(session) => {
                dispose_guard_session(&session).await;
                true
            }
            None => false,
        }
    }

    async fn wait_for_guard_login(
        self: &Arc<Self>,
        session: &Arc<GuardSession>,
        completed_rx: &mut watch::Receiver<Option<Result<AccountProfile, String>>>,
        prompt_rx: &mut watch::Receiver<Option<GuardPrompt>>,
        wait: Duration,
    ) -> Result<WaitOutcome, ()> {
        match wait_for_login_event(completed_rx, prompt_rx, wait).await {
            Ok(outcome) => Ok(outcome),
            Err(()) => {
                self.remove_guard_session(&session.pending_id).await;
                Err(())
            }
        }
    }

    /// Logs in with a Steam username and password. May immediately return an
    /// authenticated profile, a Steam Guard prompt, or an error.
    pub async fn login_with_credentials(
        self: &Arc<Self>,
        username: &str,
        password: &str,
    ) -> LoginResponse {
        let trimmed_username = username.trim();
        if trimmed_username.is_empty() || password.trim().is_empty() {
            return LoginResponse::Error {
                message: INVALID_CREDENTIALS_MESSAGE.to_string(),
            };
        }
        if self.is_shutting_down() {
            return LoginResponse::Error {
                message: ENGINE_SHUTTING_DOWN_MESSAGE.to_string(),
            };
        }
        self.reap_expired_guard_sessions().await;
        self.dispose_all_guard_sessions().await;

        let client = SteamClient::new();
        let (connected_sender, connected_rx) = SharedSender::<Result<(), String>>::new();
        let connected_sender = Arc::new(connected_sender);
        let connected_sub = client.subscribe::<ConnectedCallback>(Box::new({
            let sender = Arc::clone(&connected_sender);
            move |_| sender.send(Ok(()))
        }));
        let disconnected_sub = client.subscribe::<DisconnectedCallback>(Box::new({
            let sender = Arc::clone(&connected_sender);
            move |_| sender.send(Err(CONNECT_ERROR_MESSAGE.to_string()))
        }));

        let pump_cancel = CancellationToken::new();
        let pump_client = Arc::clone(&client);
        let pump_token = pump_cancel.clone();
        let pump_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = pump_token.cancelled() => break,
                    _ = pump_client.run_wait_callbacks_timeout(Duration::from_millis(500)) => {}
                }
            }
        });

        if client.connect(None).is_err() {
            cleanup_ephemeral(
                Arc::clone(&client),
                &pump_cancel,
                Some(pump_handle),
                vec![connected_sub, disconnected_sub],
            )
            .await;
            return LoginResponse::Error {
                message: CONNECT_ERROR_MESSAGE.to_string(),
            };
        }

        let connected = match tokio::time::timeout(CONNECT_TIMEOUT, connected_rx).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(message))) => Err(message),
            Ok(Err(_)) => Err(CONNECT_ERROR_MESSAGE.to_string()),
            Err(_) => Err(CONNECT_TIMEOUT_MESSAGE.to_string()),
        };
        if let Err(message) = connected {
            cleanup_ephemeral(
                Arc::clone(&client),
                &pump_cancel,
                Some(pump_handle),
                vec![connected_sub, disconnected_sub],
            )
            .await;
            return LoginResponse::Error { message };
        }
        client.unsubscribe(connected_sub);
        client.unsubscribe(disconnected_sub);

        let guard_cancel = CancellationToken::new();
        let authenticator = Arc::new(InteractiveGuardAuthenticator::with_cancel(
            trimmed_username.to_string(),
            guard_cancel.clone(),
        ));
        // Subscribe before starting the auth session so a prompt raised
        // immediately by the poller is not lost.
        let mut prompt_rx = authenticator.subscribe_prompt();

        let details = AuthSessionDetails {
            username: Some(trimmed_username.to_string()),
            password: Some(password.to_string()),
            device_friendly_name: Some("Ultra Steam Manager".to_string()),
            is_persistent_session: true,
            website_id: Some("Client".to_string()),
            authenticator: Some(Arc::clone(&authenticator) as Arc<dyn IAuthenticator>),
            ..AuthSessionDetails::new()
        };
        let auth_session = match client
            .authentication()
            .begin_auth_session_via_credentials(&details)
            .await
        {
            Ok(session) => session,
            Err(err) => {
                let message = map_steam_auth_error(&err);
                cleanup_ephemeral(
                    Arc::clone(&client),
                    &pump_cancel,
                    Some(pump_handle),
                    Vec::new(),
                )
                .await;
                return LoginResponse::Error { message };
            }
        };

        let pending_id = authenticator.pending_id().to_string();
        let auth_session: Arc<dyn GuardAuth> =
            Arc::new(CredentialsGuardAuth(Arc::new(auth_session)));
        let (completed_tx, mut completed_rx) =
            watch::channel::<Option<Result<AccountProfile, String>>>(None);
        let session = Arc::new(GuardSession {
            pending_id: pending_id.clone(),
            username: trimmed_username.to_string(),
            authenticator: Arc::clone(&authenticator),
            auth_session,
            client: Arc::clone(&client),
            cancel: guard_cancel.clone(),
            pump_cancel: pump_cancel.clone(),
            pump_handle: Mutex::new(Some(pump_handle)),
            poll_handle: Mutex::new(None),
            completed_tx: completed_tx.clone(),
            created_at: Instant::now(),
        });
        let (inserted, replaced) = {
            let mut guards = lock_pending_guards(self);
            if self.is_shutting_down() {
                (false, Vec::new())
            } else {
                // Single active credentials login: replace (and drain) any
                // guard session inserted by a concurrent login attempt.
                let replaced: Vec<Arc<GuardSession>> =
                    guards.drain().map(|(_, existing)| existing).collect();
                guards.insert(pending_id.clone(), Arc::clone(&session));
                (true, replaced)
            }
        };
        for stale in replaced {
            dispose_guard_session(&stale).await;
        }
        if !inserted {
            dispose_guard_session(&session).await;
            return LoginResponse::Error {
                message: ENGINE_SHUTTING_DOWN_MESSAGE.to_string(),
            };
        }

        let poll_engine = Arc::clone(self);
        let poll_session = Arc::clone(&session);
        let poll_handle = tokio::spawn(async move {
            let outcome = poll_guard_to_completion(&poll_engine, &poll_session).await;
            finish_guard_poll(&poll_session, outcome).await;
        });
        {
            let mut handle = session
                .poll_handle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *handle = Some(poll_handle);
        }

        let wait = self
            .wait_for_guard_login(
                &session,
                &mut completed_rx,
                &mut prompt_rx,
                AUTH_WAIT_TIMEOUT,
            )
            .await;

        match wait {
            Ok(WaitOutcome::Completed(Ok(account))) => {
                self.remove_guard_session(&pending_id).await;
                LoginResponse::Authenticated { account }
            }
            Ok(WaitOutcome::Completed(Err(message))) => {
                self.remove_guard_session(&pending_id).await;
                LoginResponse::Error { message }
            }
            Ok(WaitOutcome::Prompt(prompt)) => LoginResponse::GuardRequired {
                pending_id: session.pending_id.clone(),
                guard_kind: prompt.guard_kind,
                hint: prompt.hint,
            },
            Ok(WaitOutcome::Closed) => {
                self.remove_guard_session(&pending_id).await;
                LoginResponse::Error {
                    message: GUARD_NOT_FOUND_MESSAGE.to_string(),
                }
            }
            Err(()) => {
                self.remove_guard_session(&pending_id).await;
                LoginResponse::Error {
                    message: AUTH_TIMEOUT_MESSAGE.to_string(),
                }
            }
        }
    }

    /// Supplies a Steam Guard code (or waits for mobile confirmation) for a
    /// pending credentials login.
    pub async fn submit_guard_code(
        self: &Arc<Self>,
        pending_id: &str,
        code: Option<&str>,
    ) -> LoginResponse {
        self.submit_guard_code_with_timeouts(
            pending_id,
            code,
            DEVICE_CONFIRM_WAIT,
            AUTH_WAIT_TIMEOUT,
        )
        .await
    }

    async fn submit_guard_code_with_timeouts(
        self: &Arc<Self>,
        pending_id: &str,
        code: Option<&str>,
        device_wait: Duration,
        auth_wait: Duration,
    ) -> LoginResponse {
        let trimmed_pending = pending_id.trim();
        if trimmed_pending.is_empty() {
            return LoginResponse::Error {
                message: GUARD_NOT_FOUND_MESSAGE.to_string(),
            };
        }
        self.reap_expired_guard_sessions().await;
        let session = {
            let guards = lock_pending_guards(self);
            guards.get(trimmed_pending).cloned()
        };
        let Some(session) = session else {
            return LoginResponse::Error {
                message: GUARD_NOT_FOUND_MESSAGE.to_string(),
            };
        };
        if session.is_expired(Instant::now(), GUARD_SESSION_TTL) {
            self.remove_guard_session(trimmed_pending).await;
            return LoginResponse::Error {
                message: GUARD_NOT_FOUND_MESSAGE.to_string(),
            };
        }
        let trimmed_code = code.unwrap_or("").trim();

        if session.authenticator.current_guard_kind() == "device_confirm" {
            if !trimmed_code.is_empty() {
                if let Err(err) = session
                    .auth_session
                    .send_steam_guard_code(
                        trimmed_code,
                        EAuthSessionGuardType::KEAuthSessionGuardTypeDeviceCode,
                    )
                    .await
                {
                    return LoginResponse::Error {
                        message: map_steam_auth_error(&err),
                    };
                }
            }

            let mut completed_rx = session.completed_tx.subscribe();
            return match wait_for_guard_completion(&mut completed_rx, device_wait).await {
                CompletionWait::Completed(Ok(account)) => {
                    self.remove_guard_session(trimmed_pending).await;
                    LoginResponse::Authenticated { account }
                }
                CompletionWait::Completed(Err(message)) => {
                    self.remove_guard_session(trimmed_pending).await;
                    LoginResponse::Error { message }
                }
                CompletionWait::TimedOut => LoginResponse::GuardRequired {
                    pending_id: session.pending_id.clone(),
                    guard_kind: "device_confirm".to_string(),
                    hint: Some(DEVICE_CONFIRM_WAIT_HINT.to_string()),
                },
                CompletionWait::Closed => {
                    self.remove_guard_session(trimmed_pending).await;
                    LoginResponse::Error {
                        message: GUARD_NOT_FOUND_MESSAGE.to_string(),
                    }
                }
            };
        }

        if trimmed_code.is_empty() {
            return LoginResponse::Error {
                message: EMPTY_CODE_MESSAGE.to_string(),
            };
        }

        let mut completed_rx = session.completed_tx.subscribe();
        let mut prompt_rx = session.authenticator.subscribe_prompt();
        let previous_sequence = prompt_rx
            .borrow()
            .as_ref()
            .map(|prompt| prompt.sequence)
            .unwrap_or(0);
        if !session.authenticator.provide_code(trimmed_code.to_string()) {
            return LoginResponse::Error {
                message: PROVIDE_CODE_FAILED_MESSAGE.to_string(),
            };
        }

        match wait_for_submit_outcome(
            &mut completed_rx,
            &mut prompt_rx,
            previous_sequence,
            auth_wait,
        )
        .await
        {
            SubmitWait::Outcome(WaitOutcome::Completed(Ok(account))) => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Authenticated { account }
            }
            SubmitWait::Outcome(WaitOutcome::Completed(Err(message))) => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Error { message }
            }
            SubmitWait::Outcome(WaitOutcome::Prompt(prompt)) => LoginResponse::GuardRequired {
                pending_id: session.pending_id.clone(),
                guard_kind: prompt.guard_kind,
                hint: prompt.hint,
            },
            SubmitWait::Outcome(WaitOutcome::Closed) => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Error {
                    message: GUARD_NOT_FOUND_MESSAGE.to_string(),
                }
            }
            SubmitWait::TimedOut => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Error {
                    message: AUTH_TIMEOUT_MESSAGE.to_string(),
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn insert_test_guard_session(engine: &Arc<SteamEngine>) -> String {
    struct NoopGuardAuth;

    #[async_trait]
    impl GuardAuth for NoopGuardAuth {
        async fn send_steam_guard_code(
            &self,
            _code: &str,
            _code_type: EAuthSessionGuardType,
        ) -> Result<(), SteamError> {
            Ok(())
        }

        async fn polling_wait_for_result(
            &self,
            cancellation: CancellationToken,
        ) -> Result<AuthPollResult, SteamError> {
            cancellation.cancelled().await;
            Err(SteamError::Cancelled)
        }
    }

    let pending_id = format!("test-{}", random_hex_32());
    let cancel = CancellationToken::new();
    let authenticator = Arc::new(InteractiveGuardAuthenticator::with_cancel(
        "tester".to_string(),
        cancel.clone(),
    ));
    let (completed_tx, _) = watch::channel(None);
    let session = Arc::new(GuardSession {
        pending_id: pending_id.clone(),
        username: "tester".to_string(),
        authenticator,
        auth_session: Arc::new(NoopGuardAuth),
        client: SteamClient::new(),
        cancel,
        pump_cancel: CancellationToken::new(),
        pump_handle: Mutex::new(None),
        poll_handle: Mutex::new(None),
        completed_tx,
        created_at: Instant::now(),
    });
    lock_pending_guards(engine).insert(pending_id.clone(), session);
    pending_id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::SecretVault;
    use crate::services::http::HttpClient;
    use crate::services::local_steam::LocalSteam;
    use crate::storage::Storage;
    use std::time::Duration;
    use tokio::sync::watch;

    async fn wait_prompt_after(
        rx: &mut watch::Receiver<Option<GuardPrompt>>,
        previous_sequence: u64,
    ) -> GuardPrompt {
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if let Some(prompt) = rx.borrow().clone() {
                    if prompt.sequence > previous_sequence {
                        return prompt;
                    }
                }
                rx.changed().await.expect("prompt sender dropped");
            }
        })
        .await
        .expect("prompt timeout")
    }

    enum FakePoll {
        Pending,
        ReturnAfterCancel(AuthPollResult),
    }

    struct FakeGuardAuth {
        sent: Mutex<Vec<(String, EAuthSessionGuardType)>>,
        poll: Mutex<FakePoll>,
    }

    impl FakeGuardAuth {
        fn new() -> Self {
            Self {
                sent: Mutex::new(Vec::new()),
                poll: Mutex::new(FakePoll::Pending),
            }
        }

        fn return_after_cancel(&self, result: AuthPollResult) {
            *self
                .poll
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                FakePoll::ReturnAfterCancel(result);
        }

        fn sent_codes(&self) -> Vec<(String, EAuthSessionGuardType)> {
            self.sent
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    #[async_trait]
    impl GuardAuth for FakeGuardAuth {
        async fn send_steam_guard_code(
            &self,
            code: &str,
            code_type: EAuthSessionGuardType,
        ) -> Result<(), SteamError> {
            self.sent
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push((code.to_string(), code_type));
            Ok(())
        }

        async fn polling_wait_for_result(
            &self,
            cancellation: CancellationToken,
        ) -> Result<AuthPollResult, SteamError> {
            let behavior = {
                let poll = self
                    .poll
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                match &*poll {
                    FakePoll::Pending => None,
                    FakePoll::ReturnAfterCancel(result) => Some(result.clone()),
                }
            };
            cancellation.cancelled().await;
            match behavior {
                Some(result) => Ok(result),
                None => Err(SteamError::Cancelled),
            }
        }
    }

    fn sample_account() -> AccountProfile {
        AccountProfile {
            key: "steamkit:76561198000000000".into(),
            mode: "steamkit".into(),
            steam_id: "76561198000000000".into(),
            username: "alice".into(),
            persona_name: "Alice".into(),
            avatar_url: None,
            persona_state: "Online".into(),
            custom_status: None,
        }
    }

    fn make_guard_session(
        pending_id: &str,
        auth: Arc<dyn GuardAuth>,
        created_at: Instant,
    ) -> Arc<GuardSession> {
        let cancel = CancellationToken::new();
        let authenticator = Arc::new(InteractiveGuardAuthenticator::with_cancel(
            "alice".to_string(),
            cancel.clone(),
        ));
        let (completed_tx, _) = watch::channel(None);
        Arc::new(GuardSession {
            pending_id: pending_id.to_string(),
            username: "alice".to_string(),
            authenticator,
            auth_session: auth,
            client: SteamClient::new(),
            cancel,
            pump_cancel: CancellationToken::new(),
            pump_handle: Mutex::new(None),
            poll_handle: Mutex::new(None),
            completed_tx,
            created_at,
        })
    }

    fn insert_guard(engine: &Arc<SteamEngine>, session: &Arc<GuardSession>) {
        lock_pending_guards(engine).insert(session.pending_id.clone(), Arc::clone(session));
    }

    #[tokio::test]
    async fn device_code_prompt_flow() {
        let auth = Arc::new(InteractiveGuardAuthenticator::new("alice".into()));
        assert_eq!(auth.pending_id().len(), 32);
        assert_eq!(auth.current_guard_kind(), "device_code");

        let mut prompt_rx = auth.subscribe_prompt();
        let task_auth = Arc::clone(&auth);
        let waiter = tokio::spawn(async move { task_auth.get_device_code(false).await });

        let prompt = wait_prompt_after(&mut prompt_rx, 0).await;
        assert_eq!(prompt.guard_kind, "device_code");
        assert_eq!(
            prompt.hint.as_deref(),
            Some("Nhập mã Steam Guard 5 ký tự từ ứng dụng Steam Mobile.")
        );
        assert_eq!(prompt.sequence, 1);

        assert!(auth.provide_code("8K4X9".into()));
        assert!(!auth.provide_code("second".into()));

        let code = waiter.await.unwrap().unwrap();
        assert_eq!(code, "8K4X9");
    }

    #[tokio::test]
    async fn device_code_previous_incorrect_hint() {
        let auth = Arc::new(InteractiveGuardAuthenticator::new("alice".into()));
        let mut prompt_rx = auth.subscribe_prompt();
        let task_auth = Arc::clone(&auth);
        let waiter = tokio::spawn(async move { task_auth.get_device_code(true).await });

        let prompt = wait_prompt_after(&mut prompt_rx, 0).await;
        assert_eq!(prompt.guard_kind, "device_code");
        assert_eq!(
            prompt.hint.as_deref(),
            Some("Mã Steam Guard không chính xác, vui lòng nhập mã mới.")
        );
        assert_eq!(prompt.sequence, 1);

        assert!(auth.provide_code("ABCDE".into()));
        assert_eq!(waiter.await.unwrap().unwrap(), "ABCDE");
    }

    #[tokio::test]
    async fn email_code_hints_and_sequence() {
        let auth = Arc::new(InteractiveGuardAuthenticator::new("alice".into()));
        let mut prompt_rx = auth.subscribe_prompt();

        let task_auth = Arc::clone(&auth);
        let waiter =
            tokio::spawn(async move { task_auth.get_email_code("a@example.com", false).await });
        let prompt = wait_prompt_after(&mut prompt_rx, 0).await;
        assert_eq!(prompt.guard_kind, "email_code");
        assert_eq!(prompt.hint.as_deref(), Some("a@example.com"));
        assert_eq!(prompt.sequence, 1);
        assert_eq!(auth.current_guard_kind(), "email_code");
        assert!(auth.provide_code("12345".into()));
        assert_eq!(waiter.await.unwrap().unwrap(), "12345");

        let task_auth = Arc::clone(&auth);
        let waiter =
            tokio::spawn(async move { task_auth.get_email_code("a@example.com", true).await });
        let prompt = wait_prompt_after(&mut prompt_rx, 1).await;
        assert_eq!(prompt.guard_kind, "email_code");
        assert_eq!(
            prompt.hint.as_deref(),
            Some("Mã email trước đó không đúng (a@example.com).")
        );
        assert_eq!(prompt.sequence, 2);
        assert!(auth.provide_code("54321".into()));
        assert_eq!(waiter.await.unwrap().unwrap(), "54321");
    }

    #[tokio::test]
    async fn device_confirmation_prompt_returns_true() {
        let auth = InteractiveGuardAuthenticator::new("alice".into());
        let mut prompt_rx = auth.subscribe_prompt();

        assert!(auth.accept_device_confirmation().await.unwrap());
        assert_eq!(auth.current_guard_kind(), "device_confirm");
        let prompt = prompt_rx.borrow_and_update().clone().unwrap();
        assert_eq!(prompt.guard_kind, "device_confirm");
        assert_eq!(
            prompt.hint.as_deref(),
            Some("Chấp thuận đăng nhập trên Steam Mobile hoặc nhập mã Guard 5 ký tự.")
        );
        assert_eq!(prompt.sequence, 1);
    }

    #[test]
    fn provide_code_returns_false_without_pending_prompt() {
        let auth = InteractiveGuardAuthenticator::new("alice".into());
        assert!(!auth.provide_code("8K4X9".into()));
    }

    #[tokio::test]
    async fn prompt_sequence_increments() {
        let auth = InteractiveGuardAuthenticator::new("alice".into());
        let mut prompt_rx = auth.subscribe_prompt();

        assert!(auth.accept_device_confirmation().await.unwrap());
        assert_eq!(prompt_rx.borrow_and_update().clone().unwrap().sequence, 1);

        assert!(auth.accept_device_confirmation().await.unwrap());
        assert_eq!(prompt_rx.borrow_and_update().clone().unwrap().sequence, 2);
    }

    #[tokio::test]
    async fn cancelled_waiter_returns_error() {
        let cancel = CancellationToken::new();
        let auth = Arc::new(InteractiveGuardAuthenticator::with_cancel(
            "alice".into(),
            cancel.clone(),
        ));
        let task_auth = Arc::clone(&auth);
        let waiter = tokio::spawn(async move { task_auth.get_device_code(false).await });

        tokio::time::sleep(Duration::from_millis(10)).await;
        cancel.cancel();
        assert!(waiter.await.unwrap().is_err());
    }

    fn test_engine() -> (tempfile::TempDir, Arc<SteamEngine>) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([9u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(storage, local_steam);
        (dir, engine)
    }

    #[tokio::test]
    async fn login_with_credentials_rejects_empty_input() {
        let (_dir, engine) = test_engine();
        assert_eq!(
            engine.login_with_credentials("   ", "pw").await,
            LoginResponse::Error {
                message: "Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu Steam.".into()
            }
        );
        assert_eq!(
            engine.login_with_credentials("alice", "  ").await,
            LoginResponse::Error {
                message: "Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu Steam.".into()
            }
        );
    }

    #[tokio::test]
    async fn submit_guard_code_unknown_pending_returns_error() {
        let (_dir, engine) = test_engine();
        assert_eq!(
            engine.submit_guard_code("missing", Some("12345")).await,
            LoginResponse::Error {
                message: "Phiên xác thực Steam Guard không tồn tại hoặc đã hoàn tất.".into()
            }
        );
        assert_eq!(
            engine.submit_guard_code("", None).await,
            LoginResponse::Error {
                message: "Phiên xác thực Steam Guard không tồn tại hoặc đã hoàn tất.".into()
            }
        );
    }

    #[test]
    fn prompt_struct_is_cloneable_and_comparable() {
        let prompt = GuardPrompt {
            guard_kind: "device_code".into(),
            hint: None,
            sequence: 3,
        };
        assert_eq!(prompt.clone(), prompt);
    }

    #[tokio::test]
    async fn cancel_guard_session_cancels_device_code_waiter_engine_path() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-cancel",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        insert_guard(&engine, &session);
        let mut prompt_rx = session.authenticator.subscribe_prompt();
        let waiter_auth = Arc::clone(&session.authenticator);
        let waiter = tokio::spawn(async move { waiter_auth.get_device_code(false).await });
        wait_prompt_after(&mut prompt_rx, 0).await;

        assert!(engine.cancel_guard_session("p-cancel").await);
        assert!(!engine.cancel_guard_session("p-cancel").await);
        assert!(!engine.cancel_guard_session("missing").await);
        assert!(!lock_pending_guards(&engine).contains_key("p-cancel"));
        assert!(session.cancel.is_cancelled());
        assert!(waiter.await.unwrap().is_err());
        assert!(matches!(
            session.completed_tx.borrow().clone(),
            Some(Err(message)) if message == GUARD_NOT_FOUND_MESSAGE
        ));
    }

    #[tokio::test]
    async fn submit_guard_code_wrong_code_reprompts_then_completion_removes_session() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-reprompt",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        insert_guard(&engine, &session);
        let mut prompt_rx = session.authenticator.subscribe_prompt();
        let driver_auth = Arc::clone(&session.authenticator);
        let completed_tx = session.completed_tx.clone();
        let expected_account = sample_account();
        let driver_account = expected_account.clone();
        let driver = tokio::spawn(async move {
            let first = driver_auth.get_device_code(false).await.unwrap();
            assert_eq!(first, "WRONG");
            let second = driver_auth.get_device_code(true).await.unwrap();
            assert_eq!(second, "RIGHT");
            let _ = completed_tx.send_replace(Some(Ok(driver_account)));
        });
        assert_eq!(wait_prompt_after(&mut prompt_rx, 0).await.sequence, 1);

        let reprompt = engine.submit_guard_code("p-reprompt", Some("WRONG")).await;
        assert_eq!(
            reprompt,
            LoginResponse::GuardRequired {
                pending_id: "p-reprompt".into(),
                guard_kind: "device_code".into(),
                hint: Some("Mã Steam Guard không chính xác, vui lòng nhập mã mới.".into()),
            }
        );
        assert!(lock_pending_guards(&engine).contains_key("p-reprompt"));

        let authenticated = engine.submit_guard_code("p-reprompt", Some("RIGHT")).await;
        assert_eq!(
            authenticated,
            LoginResponse::Authenticated {
                account: expected_account
            }
        );
        assert!(!lock_pending_guards(&engine).contains_key("p-reprompt"));
        assert!(session.cancel.is_cancelled());
        driver.await.unwrap();
    }

    #[tokio::test]
    async fn submit_guard_code_terminal_error_removes_pending_session() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-terminal-err",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        insert_guard(&engine, &session);
        let mut prompt_rx = session.authenticator.subscribe_prompt();
        let driver_auth = Arc::clone(&session.authenticator);
        let completed_tx = session.completed_tx.clone();
        let driver = tokio::spawn(async move {
            let _ = driver_auth.get_device_code(false).await.unwrap();
            let _ = completed_tx.send_replace(Some(Err("Mã không hợp lệ.".to_string())));
        });
        wait_prompt_after(&mut prompt_rx, 0).await;

        let response = engine
            .submit_guard_code("p-terminal-err", Some("ABCDE"))
            .await;
        assert_eq!(
            response,
            LoginResponse::Error {
                message: "Mã không hợp lệ.".into()
            }
        );
        assert!(!lock_pending_guards(&engine).contains_key("p-terminal-err"));
        assert!(session.cancel.is_cancelled());
        driver.await.unwrap();
    }

    #[tokio::test]
    async fn device_confirm_empty_code_times_out_to_guard_required_hint() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-confirm",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        assert!(session
            .authenticator
            .accept_device_confirmation()
            .await
            .unwrap());
        insert_guard(&engine, &session);

        let response = engine
            .submit_guard_code_with_timeouts(
                "p-confirm",
                None,
                Duration::from_millis(30),
                Duration::from_millis(30),
            )
            .await;
        assert_eq!(
            response,
            LoginResponse::GuardRequired {
                pending_id: "p-confirm".into(),
                guard_kind: "device_confirm".into(),
                hint: Some("Đang chờ xác nhận trên ứng dụng Steam Mobile...".into()),
            }
        );
        assert!(lock_pending_guards(&engine).contains_key("p-confirm"));
        assert!(!session.cancel.is_cancelled());
        assert!(auth.sent_codes().is_empty());
    }

    #[tokio::test]
    async fn device_confirm_code_is_sent_and_waits_before_timeout() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-confirm-code",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        assert!(session
            .authenticator
            .accept_device_confirmation()
            .await
            .unwrap());
        insert_guard(&engine, &session);

        let response = engine
            .submit_guard_code_with_timeouts(
                "p-confirm-code",
                Some("  ABCDE "),
                Duration::from_millis(30),
                Duration::from_millis(30),
            )
            .await;
        assert_eq!(
            response,
            LoginResponse::GuardRequired {
                pending_id: "p-confirm-code".into(),
                guard_kind: "device_confirm".into(),
                hint: Some("Đang chờ xác nhận trên ứng dụng Steam Mobile...".into()),
            }
        );
        assert_eq!(
            auth.sent_codes(),
            vec![(
                "ABCDE".to_string(),
                EAuthSessionGuardType::KEAuthSessionGuardTypeDeviceCode
            )]
        );
    }

    #[tokio::test]
    async fn device_confirm_completed_result_removes_session() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-confirm-done",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        assert!(session
            .authenticator
            .accept_device_confirmation()
            .await
            .unwrap());
        let expected_account = sample_account();
        let _ = session
            .completed_tx
            .send_replace(Some(Ok(expected_account.clone())));
        insert_guard(&engine, &session);

        let response = engine
            .submit_guard_code_with_timeouts(
                "p-confirm-done",
                None,
                Duration::from_millis(30),
                Duration::from_millis(30),
            )
            .await;
        assert_eq!(
            response,
            LoginResponse::Authenticated {
                account: expected_account
            }
        );
        assert!(!lock_pending_guards(&engine).contains_key("p-confirm-done"));
        assert!(session.cancel.is_cancelled());
    }

    #[tokio::test]
    async fn submit_guard_code_wait_timeout_disposes_session() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let session = make_guard_session(
            "p-submit-timeout",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        let mut prompt_rx = session.authenticator.subscribe_prompt();
        let waiter_auth = Arc::clone(&session.authenticator);
        let waiter = tokio::spawn(async move { waiter_auth.get_device_code(false).await });
        wait_prompt_after(&mut prompt_rx, 0).await;
        insert_guard(&engine, &session);

        let response = engine
            .submit_guard_code_with_timeouts(
                "p-submit-timeout",
                Some("ABCDE"),
                Duration::from_millis(30),
                Duration::from_millis(30),
            )
            .await;
        assert_eq!(
            response,
            LoginResponse::Error {
                message: "Hết thời gian xác thực Steam.".into()
            }
        );
        assert!(!lock_pending_guards(&engine).contains_key("p-submit-timeout"));
        assert!(session.cancel.is_cancelled());
        assert_eq!(waiter.await.unwrap().unwrap(), "ABCDE");
    }

    #[tokio::test]
    async fn expired_guard_sessions_are_reaped_and_rejected() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let old = make_guard_session(
            "p-old",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now() - Duration::from_secs(120),
        );
        let fresh = make_guard_session(
            "p-fresh",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        insert_guard(&engine, &old);
        insert_guard(&engine, &fresh);

        engine
            .reap_expired_guard_sessions_with_ttl(Duration::from_secs(60), Instant::now())
            .await;
        assert!(!lock_pending_guards(&engine).contains_key("p-old"));
        assert!(old.cancel.is_cancelled());
        assert!(lock_pending_guards(&engine).contains_key("p-fresh"));
        assert!(!fresh.cancel.is_cancelled());

        let stale = make_guard_session(
            "p-stale-submit",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now() - Duration::from_secs(700),
        );
        insert_guard(&engine, &stale);
        let response = engine
            .submit_guard_code("p-stale-submit", Some("ABCDE"))
            .await;
        assert_eq!(
            response,
            LoginResponse::Error {
                message: "Phiên xác thực Steam Guard không tồn tại hoặc đã hoàn tất.".into()
            }
        );
        assert!(!lock_pending_guards(&engine).contains_key("p-stale-submit"));
        assert!(stale.cancel.is_cancelled());

        assert!(engine.cancel_guard_session("p-fresh").await);
        assert!(!engine.cancel_guard_session("p-fresh").await);
        assert!(fresh.cancel.is_cancelled());
        assert!(lock_pending_guards(&engine).is_empty());
    }

    #[tokio::test]
    async fn dispose_all_guard_sessions_drains_and_cancels() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        let first = make_guard_session(
            "p-one",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        let second = make_guard_session("p-two", auth as Arc<dyn GuardAuth>, Instant::now());
        insert_guard(&engine, &first);
        insert_guard(&engine, &second);

        engine.dispose_all_guard_sessions().await;
        assert!(lock_pending_guards(&engine).is_empty());
        assert!(first.cancel.is_cancelled());
        assert!(second.cancel.is_cancelled());
    }

    #[tokio::test]
    async fn timed_out_guard_does_not_commit_logon() {
        let (_dir, engine) = test_engine();
        let auth = Arc::new(FakeGuardAuth::new());
        auth.return_after_cancel(AuthPollResult {
            account_name: "alice".into(),
            refresh_token: "refresh-token".into(),
            ..AuthPollResult::default()
        });
        let session = make_guard_session(
            "p-timeout-logon",
            Arc::clone(&auth) as Arc<dyn GuardAuth>,
            Instant::now(),
        );
        insert_guard(&engine, &session);
        let mut completed_rx = session.completed_tx.subscribe();
        let mut prompt_rx = session.authenticator.subscribe_prompt();
        let poll_engine = Arc::clone(&engine);
        let poll_session = Arc::clone(&session);
        let poll_task =
            tokio::spawn(
                async move { poll_guard_to_completion(&poll_engine, &poll_session).await },
            );

        let timed_out = engine
            .wait_for_guard_login(
                &session,
                &mut completed_rx,
                &mut prompt_rx,
                Duration::from_millis(30),
            )
            .await;
        assert!(timed_out.is_err());
        assert!(session.cancel.is_cancelled());
        assert!(!lock_pending_guards(&engine).contains_key("p-timeout-logon"));

        let outcome = tokio::time::timeout(Duration::from_secs(2), poll_task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            outcome.unwrap_err(),
            "Phiên đăng nhập đã bị hủy hoặc thay thế."
        );
        assert!(engine.saved_accounts().is_empty());
        assert!(engine.active_account().is_none());
        assert!(!engine.is_cm_logged_on());
    }

    #[tokio::test]
    async fn login_with_credentials_rejected_after_shutdown() {
        let (_dir, engine) = test_engine();
        engine.shutdown().await;
        assert_eq!(
            engine.login_with_credentials("alice", "password").await,
            LoginResponse::Error {
                message: "Ứng dụng đang tắt, không thể đăng nhập.".into()
            }
        );
        assert!(lock_pending_guards(&engine).is_empty());
    }
}
