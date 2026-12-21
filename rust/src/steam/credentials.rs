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
use std::time::Duration;

use async_trait::async_trait;
use steamkit::base::generated::steam_language::EResult;
use steamkit::error::SteamError;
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
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const DEVICE_CONFIRM_WAIT: Duration = Duration::from_secs(25);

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

/// An in-flight credentials login waiting for Steam Guard completion.
pub(crate) struct GuardSession {
    pending_id: String,
    username: String,
    authenticator: Arc<InteractiveGuardAuthenticator>,
    auth_session: Arc<CredentialsAuthSession>,
    client: Arc<SteamClient>,
    cancel: CancellationToken,
    pump_cancel: CancellationToken,
    pump_handle: Mutex<Option<JoinHandle<()>>>,
    completed_tx: watch::Sender<Option<Result<AccountProfile, String>>>,
}

/// Cancels, disconnects and aborts the background work of a guard session.
pub(crate) async fn dispose_guard_session(session: &GuardSession) {
    session.cancel.cancel();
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
        let auth_session = Arc::new(auth_session);
        let (completed_tx, mut completed_rx) =
            watch::channel::<Option<Result<AccountProfile, String>>>(None);
        let session = Arc::new(GuardSession {
            pending_id: pending_id.clone(),
            username: trimmed_username.to_string(),
            authenticator: Arc::clone(&authenticator),
            auth_session: Arc::clone(&auth_session),
            client: Arc::clone(&client),
            cancel: guard_cancel.clone(),
            pump_cancel: pump_cancel.clone(),
            pump_handle: Mutex::new(Some(pump_handle)),
            completed_tx: completed_tx.clone(),
        });
        lock_pending_guards(self).insert(pending_id.clone(), Arc::clone(&session));

        let poll_engine = Arc::clone(self);
        let poll_session = Arc::clone(&session);
        tokio::spawn(async move {
            // Never log `poll_result.refresh_token`; it only travels straight
            // into `logon_with_refresh_token` which persists it via Storage.
            let result = poll_session
                .auth_session
                .polling_wait_for_result(poll_session.cancel.clone())
                .await;
            let outcome: Result<AccountProfile, String> = match result {
                Ok(poll_result) => {
                    let account_name = if poll_result.account_name.trim().is_empty() {
                        poll_session.username.clone()
                    } else {
                        poll_result.account_name.clone()
                    };
                    match poll_engine
                        .logon_with_refresh_token(&account_name, &poll_result.refresh_token, None)
                        .await
                    {
                        Ok(account) => Ok(account),
                        Err(err) => Err(err.to_string()),
                    }
                }
                Err(err) => Err(map_steam_auth_error(&err)),
            };
            let _ = poll_session.completed_tx.send_replace(Some(outcome));
            poll_session.client.disconnect().await;
            poll_session.pump_cancel.cancel();
            let pump = {
                let mut handle = poll_session
                    .pump_handle
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                handle.take()
            };
            if let Some(handle) = pump {
                handle.abort();
            }
        });

        let wait = tokio::time::timeout(AUTH_WAIT_TIMEOUT, async {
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
                                if let Some(completed) = value.clone() {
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
        })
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
            Err(_) => {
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
        let trimmed_pending = pending_id.trim();
        let session = if trimmed_pending.is_empty() {
            None
        } else {
            lock_pending_guards(self).get(trimmed_pending).cloned()
        };
        let Some(session) = session else {
            return LoginResponse::Error {
                message: GUARD_NOT_FOUND_MESSAGE.to_string(),
            };
        };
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
            let wait = tokio::time::timeout(DEVICE_CONFIRM_WAIT, async {
                if let Some(result) = completed_rx.borrow().clone() {
                    return Some(result);
                }
                match completed_rx.wait_for(|value| value.is_some()).await {
                    Ok(value) => value.clone(),
                    Err(_) => Some(Err(GUARD_NOT_FOUND_MESSAGE.to_string())),
                }
            })
            .await;

            return match wait {
                Ok(Some(Ok(account))) => {
                    self.remove_guard_session(trimmed_pending).await;
                    LoginResponse::Authenticated { account }
                }
                Ok(Some(Err(message))) => {
                    self.remove_guard_session(trimmed_pending).await;
                    LoginResponse::Error { message }
                }
                _ => LoginResponse::GuardRequired {
                    pending_id: session.pending_id.clone(),
                    guard_kind: "device_confirm".to_string(),
                    hint: Some(DEVICE_CONFIRM_WAIT_HINT.to_string()),
                },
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

        let outcome = loop {
            if let Some(result) = completed_rx.borrow().clone() {
                break WaitOutcome::Completed(result);
            }
            if let Some(prompt) = prompt_rx.borrow().clone() {
                if prompt.sequence > previous_sequence {
                    break WaitOutcome::Prompt(prompt);
                }
            }
            tokio::select! {
                result = completed_rx.wait_for(|value| value.is_some()) => {
                    match result {
                        Ok(value) => {
                            if let Some(completed) = value.clone() {
                                break WaitOutcome::Completed(completed);
                            }
                        }
                        Err(_) => break WaitOutcome::Closed,
                    }
                }
                changed = prompt_rx.changed() => {
                    if changed.is_err() {
                        break WaitOutcome::Closed;
                    }
                }
            }
        };

        match outcome {
            WaitOutcome::Completed(Ok(account)) => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Authenticated { account }
            }
            WaitOutcome::Completed(Err(message)) => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Error { message }
            }
            WaitOutcome::Prompt(prompt) => LoginResponse::GuardRequired {
                pending_id: session.pending_id.clone(),
                guard_kind: prompt.guard_kind,
                hint: prompt.hint,
            },
            WaitOutcome::Closed => {
                self.remove_guard_session(trimmed_pending).await;
                LoginResponse::Error {
                    message: GUARD_NOT_FOUND_MESSAGE.to_string(),
                }
            }
        }
    }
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
}
