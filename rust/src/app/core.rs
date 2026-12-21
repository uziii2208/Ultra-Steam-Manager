//! Background Core actor: owns services, runs a single-threaded Tokio runtime
//! on a dedicated thread and communicates with the UI through commands, events
//! and an `AppState` snapshot.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::models::{AccountProfile, GameSamData, QueuedGameRef};
use crate::secrets::SecretVault;
use crate::services::artwork::{ArtResolved, ArtworkResolver};
use crate::services::card_farmer::CardFarmer;
use crate::services::discord_rpc::DiscordRpcService;
use crate::services::free_games::FreeGamesService;
use crate::services::http::HttpClient;
use crate::services::local_steam::LocalSteam;
use crate::services::timed_unlocker::TimedUnlocker;
use crate::steam::credentials::GuardPrompt;
use crate::steam::engine::{LoginResponse, QrLoginState, SteamEngine};
use crate::storage::Storage;
use crate::ui::images::{
    decode_resized_rgba, fetch_image_bytes, DecodedImage, ImageKey, ImageSource, MAX_IMAGE_BYTES,
};

use super::commands::{
    apply_patch, preferences_secret_flags, sanitize_preferences, AppState, Command, Event,
    PreferencesPatch, SharedState, ToastKind,
};

const QR_POLL_INTERVAL: Duration = Duration::from_millis(500);
const DYNAMIC_TICK_INTERVAL: Duration = Duration::from_secs(1);

type Repaint = Arc<dyn Fn() + Send + Sync>;

/// Configuration for spawning the Core actor thread.
pub struct CoreConfig {
    pub data_dir: PathBuf,
    pub repaint: Arc<dyn Fn() + Send + Sync>,
    pub auto_resume: bool,
    pub force_file_vault: bool,
}

/// Handle used by the UI thread to talk to the Core actor.
pub struct CoreHandle {
    cmd_tx: tokio::sync::mpsc::UnboundedSender<Command>,
    state: SharedState,
    events: StdMutex<std::sync::mpsc::Receiver<Event>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl CoreHandle {
    /// Spawn the Core actor on a dedicated background thread with a
    /// `current_thread` Tokio runtime. Never panics on initialization failure:
    /// the error is published into `AppState::last_error` plus a toast event.
    pub fn spawn(config: CoreConfig) -> CoreHandle {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let state: SharedState = Arc::new(RwLock::new(Arc::new(AppState::default())));
        let thread_state = Arc::clone(&state);
        let thread_events = event_tx.clone();
        let repaint_on_error = Arc::clone(&config.repaint);

        let spawn_result = std::thread::Builder::new()
            .name("usm-core".to_string())
            .spawn(move || {
                core_thread_main(config, cmd_rx, thread_state, thread_events);
            });
        let join = match spawn_result {
            Ok(handle) => Some(handle),
            Err(err) => {
                let message = format!("Không thể khởi động Core: {err}");
                let mut next = (*snapshot_of(&state)).clone();
                next.engine_ready = false;
                next.is_bootstrapping = false;
                set_last_error(&mut next, message.clone());
                *write_lock(&state) = Arc::new(next);
                let _ = event_tx.send(Event::Toast {
                    kind: ToastKind::Error,
                    title: None,
                    message,
                });
                let _ = event_tx.send(Event::StateChanged);
                (repaint_on_error)();
                None
            }
        };

        CoreHandle {
            cmd_tx,
            state,
            events: StdMutex::new(event_rx),
            join,
        }
    }

    /// Send a command to Core without blocking. Ignored if Core has exited.
    pub fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Latest published snapshot (cheap `Arc` clone).
    pub fn snapshot(&self) -> Arc<AppState> {
        snapshot_of(&self.state)
    }

    /// Drain all pending events since the last call (never blocks).
    pub fn drain_events(&self) -> Vec<Event> {
        let receiver = lock_mutex(&self.events);
        receiver.try_iter().collect()
    }

    /// Best-effort request for a graceful shutdown via `Command::Quit`.
    pub fn request_quit(&self) {
        self.send(Command::Quit);
    }

    /// Wait up to `timeout` for the Core thread to finish, then join it.
    /// If the thread is still running past the deadline it is detached.
    pub fn shutdown(&mut self, timeout: Duration) {
        let Some(handle) = self.join.take() else {
            return;
        };
        let _ = self.cmd_tx.send(Command::Quit);
        let deadline = Instant::now() + timeout;
        while !handle.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if handle.is_finished() {
            let _ = handle.join();
        }
        // Otherwise the JoinHandle is dropped here (thread detached).
    }
}

fn lock_mutex<T>(mutex: &StdMutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn set_last_error(state: &mut AppState, message: String) {
    state.last_error = Some(message);
    state.last_error_seq = state.last_error_seq.wrapping_add(1);
}

fn read_lock(shared: &SharedState) -> RwLockReadGuard<'_, Arc<AppState>> {
    shared
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_lock(shared: &SharedState) -> RwLockWriteGuard<'_, Arc<AppState>> {
    shared
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn snapshot_of(shared: &SharedState) -> Arc<AppState> {
    let guard = read_lock(shared);
    Arc::clone(&guard)
}

fn core_thread_main(
    config: CoreConfig,
    cmd_rx: tokio::sync::mpsc::UnboundedReceiver<Command>,
    state: SharedState,
    events: Sender<Event>,
) {
    let repaint = Arc::clone(&config.repaint);
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            let message = format!("Không thể khởi tạo tokio runtime: {err}");
            let mut next = (*snapshot_of(&state)).clone();
            set_last_error(&mut next, message.clone());
            next.engine_ready = false;
            next.is_bootstrapping = false;
            *write_lock(&state) = Arc::new(next);
            let _ = events.send(Event::Toast {
                kind: ToastKind::Error,
                title: None,
                message,
            });
            let _ = events.send(Event::StateChanged);
            (repaint)();
            return;
        }
    };
    runtime.block_on(run_core(config, cmd_rx, state, events));
}

async fn run_core(
    config: CoreConfig,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<Command>,
    shared: SharedState,
    events: Sender<Event>,
) {
    let repaint = Arc::clone(&config.repaint);
    let shutdown = CancellationToken::new();
    let core = match Core::initialize(&config, Arc::clone(&shared), events.clone()).await {
        Ok(core) => Some(core),
        Err(message) => {
            let mut next = (*snapshot_of(&shared)).clone();
            next.engine_ready = false;
            next.is_bootstrapping = false;
            set_last_error(&mut next, message.clone());
            *write_lock(&shared) = Arc::new(next);
            let _ = events.send(Event::Toast {
                kind: ToastKind::Error,
                title: None,
                message,
            });
            let _ = events.send(Event::StateChanged);
            (repaint)();
            None
        }
    };

    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + DYNAMIC_TICK_INTERVAL,
        DYNAMIC_TICK_INTERVAL,
    );
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = tick.tick() => {
                if let Some(core) = &core {
                    core.refresh_dynamic();
                }
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(Command::Quit) | None => {
                        shutdown.cancel();
                        break;
                    }
                    Some(cmd) => {
                        if let Some(core) = &core {
                            core.handle_command(cmd);
                        }
                    }
                }
            }
        }
    }

    match core {
        Some(core) => {
            core.shutdown_services().await;
            core.update_state(|state| {
                state.shutdown_complete = true;
            });
            core.emit(Event::StateChanged);
            core.emit(Event::ShutdownComplete);
        }
        None => {
            let mut next = (*snapshot_of(&shared)).clone();
            next.shutdown_complete = true;
            *write_lock(&shared) = Arc::new(next);
            let _ = events.send(Event::StateChanged);
            let _ = events.send(Event::ShutdownComplete);
            (repaint)();
        }
    }
}

struct Core {
    storage: Arc<Storage>,
    #[allow(dead_code)]
    http: HttpClient,
    local_steam: Arc<LocalSteam>,
    engine: Arc<SteamEngine>,
    artwork: Arc<ArtworkResolver>,
    discord: Arc<DiscordRpcService>,
    unlocker: Arc<TimedUnlocker>,
    farmer: Arc<CardFarmer>,
    free_games: Arc<FreeGamesService>,
    shared: SharedState,
    events: Sender<Event>,
    repaint: Repaint,
    auto_resume: bool,
    qr_generation: AtomicU64,
    qr_cancel: StdMutex<Option<CancellationToken>>,
    guard_generation: AtomicU64,
    guard_sequence: AtomicU64,
    library_generation: AtomicU64,
    sam_generation: AtomicU64,
    free_games_generation: AtomicU64,
}

impl Core {
    async fn initialize(
        config: &CoreConfig,
        shared: SharedState,
        events: Sender<Event>,
    ) -> Result<Arc<Self>, String> {
        let vault = if config.force_file_vault {
            SecretVault::open_file_backend(&config.data_dir)
        } else {
            SecretVault::open(&config.data_dir)
        }
        .map_err(|err| format!("Không thể mở kho bí mật: {err}"))?;
        let storage = Arc::new(
            Storage::new(config.data_dir.clone(), Arc::new(vault))
                .map_err(|err| format!("Không thể khởi tạo bộ lưu trữ: {err}"))?,
        );
        let http = HttpClient::new();
        let local_steam = Arc::new(LocalSteam::new(http.clone()));
        let engine = SteamEngine::new(Arc::clone(&storage), Arc::clone(&local_steam));
        let artwork = engine.artwork();
        let discord = DiscordRpcService::new(
            http.clone(),
            Arc::clone(&storage),
            Arc::clone(&engine),
            Arc::clone(&artwork),
        );
        let unlocker = TimedUnlocker::new(Arc::clone(&engine), Arc::clone(&storage));
        let farmer = CardFarmer::new(Arc::clone(&engine), Arc::clone(&storage), http.clone());
        let free_games = Arc::new(FreeGamesService::new(http.clone()));
        let free_giveaway_count = free_games.cached_giveaway_count() as i32;

        let core = Arc::new(Self {
            storage: Arc::clone(&storage),
            http,
            local_steam: Arc::clone(&local_steam),
            engine: Arc::clone(&engine),
            artwork,
            discord: Arc::clone(&discord),
            unlocker: Arc::clone(&unlocker),
            farmer: Arc::clone(&farmer),
            free_games,
            shared: Arc::clone(&shared),
            events,
            repaint: Arc::clone(&config.repaint),
            auto_resume: config.auto_resume,
            qr_generation: AtomicU64::new(0),
            qr_cancel: StdMutex::new(None),
            guard_generation: AtomicU64::new(0),
            guard_sequence: AtomicU64::new(0),
            library_generation: AtomicU64::new(0),
            sam_generation: AtomicU64::new(0),
            free_games_generation: AtomicU64::new(0),
        });

        let real_prefs = storage.get_preferences();
        let (web_api_key_set, community_cookies_set) = preferences_secret_flags(&real_prefs);
        let local_accounts = local_steam.local_account_candidates();
        let state = AppState {
            engine_ready: true,
            last_error: None,
            last_error_seq: 0,
            is_bootstrapping: false,
            is_steam_installed: local_steam.is_steam_installed(),
            is_steam_running: local_steam.is_steam_running(),
            active_account: engine.active_account(),
            saved_accounts: storage.saved_account_profiles(),
            preferences: sanitize_preferences(&real_prefs),
            web_api_key_set,
            community_cookies_set,
            idling: engine.get_idling_status(),
            favorites: storage.favorites(),
            timed_unlocker: unlocker.get_state(),
            card_farmer: farmer.get_state(),
            discord_rpc: discord.get_status(),
            local_accounts,
            free_giveaway_count,
            ..AppState::default()
        };
        {
            *write_lock(&core.shared) = Arc::new(state);
        }
        (core.repaint)();
        core.emit(Event::StateChanged);

        if config.auto_resume {
            let auto_core = Arc::clone(&core);
            tokio::spawn(async move {
                auto_core.run_auto_resume().await;
            });
        }
        Ok(core)
    }

    fn snapshot(&self) -> Arc<AppState> {
        snapshot_of(&self.shared)
    }

    fn update_state(&self, mutate: impl FnOnce(&mut AppState)) {
        let mut next = (*self.snapshot()).clone();
        mutate(&mut next);
        {
            let mut guard = write_lock(&self.shared);
            *guard = Arc::new(next);
        }
        (self.repaint)();
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
        (self.repaint)();
    }

    fn toast(&self, kind: ToastKind, message: impl Into<String>) {
        self.emit(Event::Toast {
            kind,
            title: None,
            message: message.into(),
        });
    }

    fn set_error(&self, message: String) {
        self.update_state(|state| {
            set_last_error(state, message.clone());
        });
        self.emit(Event::StateChanged);
        self.emit(Event::Toast {
            kind: ToastKind::Error,
            title: None,
            message,
        });
    }

    /// Clear the edge-triggered `last_error` signal before a new auth attempt
    /// so repeated identical errors still produce a `None -> Some(msg)` edge.
    fn clear_last_error(&self) {
        if self.snapshot().last_error.is_none() {
            return;
        }
        self.update_state(|state| {
            state.last_error = None;
        });
        self.emit(Event::StateChanged);
    }

    fn language(&self) -> String {
        self.snapshot().preferences.language.clone()
    }

    fn resolve_game_name(&self, app_id: i32) -> String {
        let snapshot = self.snapshot();
        if let Some(name) = snapshot
            .games
            .iter()
            .find(|game| game.app_id == app_id)
            .map(|game| game.name.trim().to_string())
            .filter(|name| !name.is_empty())
        {
            return name;
        }
        let name = self.engine.get_known_game_name(app_id);
        if name.trim().is_empty() {
            format!("App {app_id}")
        } else {
            name
        }
    }

    fn refresh_dynamic(&self) {
        let idling = self.engine.get_idling_status();
        let unlocker = self.unlocker.get_state();
        let farmer = self.farmer.get_state();
        let discord = self.discord.get_status();
        let installed = self.local_steam.is_steam_installed();
        let running = self.local_steam.is_steam_running();
        let active = self.engine.active_account();

        let changed = {
            let guard = read_lock(&self.shared);
            let state = &**guard;
            state.idling != idling
                || state.timed_unlocker != unlocker
                || state.card_farmer != farmer
                || state.discord_rpc != discord
                || state.is_steam_installed != installed
                || state.is_steam_running != running
                || state.active_account != active
        };
        if !changed {
            return;
        }
        self.update_state(|state| {
            state.idling = idling;
            state.timed_unlocker = unlocker;
            state.card_farmer = farmer;
            state.discord_rpc = discord;
            state.is_steam_installed = installed;
            state.is_steam_running = running;
            state.active_account = active;
        });
        self.emit(Event::StateChanged);
    }

    async fn run_auto_resume(self: &Arc<Self>) {
        match self.engine.initialize_and_auto_resume().await {
            Ok(profile) => {
                let saved = self.engine.saved_accounts();
                let idling = self.engine.get_idling_status();
                let unlocker_state = self.unlocker.get_state();
                let farmer_state = self.farmer.get_state();
                let had_account = profile.is_some();
                if had_account {
                    self.invalidate_account_scoped_tasks();
                }
                self.update_state(|state| {
                    apply_account_change(state, profile, saved);
                    state.idling = idling;
                    state.timed_unlocker = unlocker_state;
                    state.card_farmer = farmer_state;
                    if had_account {
                        state.last_error = None;
                    }
                });
                self.emit(Event::StateChanged);
                if had_account {
                    self.start_refresh_library(false);
                }
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    async fn refresh_bootstrap(self: &Arc<Self>) {
        self.update_state(|state| {
            state.is_bootstrapping = true;
        });
        self.emit(Event::StateChanged);

        let previous_active = self.snapshot().active_account.clone();
        let mut error = None;
        let mut active = self.engine.active_account();
        if self.auto_resume && active.is_none() {
            match self.engine.initialize_and_auto_resume().await {
                Ok(profile) => {
                    if profile.is_some() {
                        active = profile;
                    }
                }
                Err(err) => error = Some(err.to_string()),
            }
        }
        if account_identity_changed(previous_active.as_ref(), active.as_ref()) {
            self.invalidate_account_scoped_tasks();
        }
        let local_accounts = self.local_steam.local_account_candidates();
        let saved = self.engine.saved_accounts();
        let installed = self.local_steam.is_steam_installed();
        let running = self.local_steam.is_steam_running();
        let idling = self.engine.get_idling_status();
        let unlocker_state = self.unlocker.get_state();
        let farmer_state = self.farmer.get_state();
        let discord = self.discord.get_status();
        let real_prefs = self.storage.get_preferences();
        let (web_api_key_set, community_cookies_set) = preferences_secret_flags(&real_prefs);
        let sanitized = sanitize_preferences(&real_prefs);
        let error_clone = error.clone();
        self.update_state(|state| {
            state.is_bootstrapping = false;
            state.is_steam_installed = installed;
            state.is_steam_running = running;
            apply_account_change(state, active, saved);
            state.idling = idling;
            state.timed_unlocker = unlocker_state;
            state.card_farmer = farmer_state;
            state.discord_rpc = discord;
            state.preferences = sanitized;
            state.web_api_key_set = web_api_key_set;
            state.community_cookies_set = community_cookies_set;
            state.local_accounts = local_accounts.clone();
            match error_clone {
                Some(message) => set_last_error(state, message),
                None => state.last_error = None,
            }
        });
        self.emit(Event::LocalAccountsLoaded(local_accounts));
        self.emit(Event::StateChanged);
        if let Some(message) = error {
            self.emit(Event::Toast {
                kind: ToastKind::Error,
                title: None,
                message,
            });
        }
    }

    fn start_refresh_library(self: &Arc<Self>, refresh: bool) {
        let core = Arc::clone(self);
        let generation = self.library_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.update_state(|state| {
            state.games_loading = true;
        });
        self.emit(Event::StateChanged);
        tokio::spawn(async move {
            let result = core.engine.get_games_library(refresh).await;
            if !generation_matches(&core.library_generation, generation) {
                return;
            }
            match result {
                Ok(games) => {
                    core.update_state(|state| {
                        state.games = Arc::new(games);
                        state.games_loading = false;
                        state.games_loaded_once = true;
                    });
                    core.emit(Event::StateChanged);
                }
                Err(err) => {
                    let message = err.to_string();
                    core.update_state(|state| {
                        state.games_loading = false;
                        state.games_loaded_once = true;
                        set_last_error(state, message.clone());
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::Toast {
                        kind: ToastKind::Error,
                        title: None,
                        message,
                    });
                }
            }
        });
    }
    fn handle_command(self: &Arc<Self>, cmd: Command) {
        match cmd {
            Command::Quit => {}
            Command::RefreshBootstrap => {
                let core = Arc::clone(self);
                tokio::spawn(async move {
                    core.refresh_bootstrap().await;
                });
            }
            Command::RefreshLibrary { refresh } => self.start_refresh_library(refresh),
            Command::ToggleFavorite { app_id } => self.handle_toggle_favorite(app_id),
            Command::UpdatePreferences { patch } => self.handle_update_preferences(patch),
            Command::UpdatePresence {
                persona_state,
                custom_status,
            } => self.handle_update_presence(&persona_state, custom_status.as_deref()),
            Command::BeginQrLogin => self.handle_begin_qr_login(),
            Command::CancelQrLogin { session_id } => self.handle_cancel_qr_login(&session_id),
            Command::LoginCredentials { username, password } => {
                self.handle_login_credentials(username, password);
            }
            Command::SubmitGuardCode { pending_id, code } => {
                self.handle_submit_guard_code(pending_id, code);
            }
            Command::CancelGuard { pending_id } => self.handle_cancel_guard(&pending_id),
            Command::RefreshLocalAccounts => self.handle_refresh_local_accounts(),
            Command::SelectLocalAccount { steam_id } => self.handle_select_local_account(steam_id),
            Command::SwitchAccount { key } => self.handle_switch_account(key),
            Command::Logout { key } => self.handle_logout(key),
            Command::RemoveSavedAccount { key } => self.handle_remove_saved_account(key),
            Command::IdleToggle { app_id } => self.handle_idle_toggle(app_id),
            Command::IdleSet { app_ids } => self.handle_idle_set(app_ids),
            Command::IdleStopAll => self.handle_idle_stop_all(),
            Command::IdleRotateNow => self.handle_idle_rotate_now(),
            Command::SetAutoIdle { app_ids, enabled } => {
                self.handle_set_auto_idle(&app_ids, enabled);
            }
            Command::PinDiscord { app_id } => self.handle_pin_discord(app_id),
            Command::LoadSam { app_id } => self.handle_load_sam(app_id),
            Command::CommitSam {
                app_id,
                unlock_ids,
                lock_ids,
                stat_updates,
            } => self.handle_commit_sam(app_id, unlock_ids, lock_ids, stat_updates),
            Command::ResetSam {
                app_id,
                reset_stats,
            } => self.handle_reset_sam(app_id, reset_stats),
            Command::UpdateUnlockerConfig {
                queue,
                min_sec,
                max_sec,
                idle_while_unlocking,
                skip_hidden,
            } => self.handle_update_unlocker_config(
                queue,
                min_sec,
                max_sec,
                idle_while_unlocking,
                skip_hidden,
            ),
            Command::StartUnlocker => self.handle_start_unlocker(),
            Command::StopUnlocker => self.handle_stop_unlocker(),
            Command::FarmerScan => self.handle_farmer_scan(),
            Command::StartFarmer => self.handle_start_farmer(),
            Command::StopFarmer => self.handle_stop_farmer(),
            Command::LoadFreeGames { force_refresh } => self.handle_load_free_games(force_refresh),
            Command::ClaimFreeGame {
                app_id,
                parent_app_id,
            } => self.handle_claim_free_game(app_id, parent_app_id),
            Command::SyncDiscord => self.discord.trigger_sync(),
            Command::LoadImage {
                key,
                source,
                max_size,
            } => self.handle_load_image(key, source, max_size),
            Command::OpenUrl { url } => self.handle_open_url(&url),
        }
    }

    fn handle_toggle_favorite(&self, app_id: i32) {
        match self.storage.toggle_favorite(app_id) {
            Ok(favorites) => {
                let added = favorites.contains(&app_id);
                let lang = self.language();
                self.update_state(|state| {
                    state.favorites = favorites;
                });
                self.emit(Event::StateChanged);
                let message = if added {
                    favorite_added_text(&lang)
                } else {
                    favorite_removed_text(&lang)
                };
                self.toast(ToastKind::Info, message);
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_update_preferences(&self, patch: PreferencesPatch) {
        let old = self.storage.get_preferences();
        let result = self
            .storage
            .update_preferences(|prefs| apply_patch(prefs, &patch));
        match result {
            Ok(updated) => {
                let discord_changed = old.discord_rpc_enabled != updated.discord_rpc_enabled
                    || old.discord_rpc_mode != updated.discord_rpc_mode
                    || old.discord_rpc_custom_app_id != updated.discord_rpc_custom_app_id
                    || old.discord_rpc_custom_state != updated.discord_rpc_custom_state
                    || old.discord_rpc_client_id != updated.discord_rpc_client_id
                    || old.discord_rpc_show_button != updated.discord_rpc_show_button;
                let sanitized = sanitize_preferences(&updated);
                let (web_api_key_set, community_cookies_set) = preferences_secret_flags(&updated);
                let farmer_state = self.farmer.get_state();
                let lang = updated.language.clone();
                self.update_state(|state| {
                    state.preferences = sanitized;
                    state.web_api_key_set = web_api_key_set;
                    state.community_cookies_set = community_cookies_set;
                    state.card_farmer = farmer_state;
                });
                if discord_changed {
                    self.discord.trigger_sync();
                }
                self.emit(Event::StateChanged);
                self.toast(ToastKind::Success, preferences_saved_text(&lang));
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_update_presence(&self, persona_state: &str, custom_status: Option<&str>) {
        match self.engine.update_presence(persona_state, custom_status) {
            Ok(profile) => {
                let saved = self.engine.saved_accounts();
                self.update_state(|state| {
                    state.active_account = Some(profile);
                    state.saved_accounts = saved;
                });
                self.emit(Event::StateChanged);
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_begin_qr_login(self: &Arc<Self>) {
        self.clear_last_error();
        // Starting a QR flow supersedes any credentials/guard prompt and any
        // previously displayed QR session (even if the caller did not send
        // CancelQrLogin first).
        if let Some(previous_id) = self.snapshot().qr_session_id.clone() {
            let trimmed = previous_id.trim();
            if !trimmed.is_empty() {
                self.engine.cancel_qr_login(trimmed);
            }
        }
        self.guard_generation.fetch_add(1, Ordering::SeqCst);
        self.clear_guard_state();

        let token = CancellationToken::new();
        {
            let mut guard = lock_mutex(&self.qr_cancel);
            if let Some(previous) = guard.replace(token.clone()) {
                previous.cancel();
            }
        }
        let generation = self.qr_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.update_state(|state| {
            state.qr_session_id = None;
            state.qr_state = None;
        });
        self.emit(Event::StateChanged);

        let core = Arc::clone(self);
        tokio::spawn(async move {
            // Never drop `start_qr_login()`: its future owns a pump task and
            // live CM connection that only clean up on normal return. Await
            // it to completion; if this attempt was superseded while
            // connecting, cancel the returned session immediately instead.
            let start = match core.engine.start_qr_login().await {
                Ok(start) => {
                    if qr_result_is_stale(&core.qr_generation, generation, &token) {
                        core.engine.cancel_qr_login(&start.session_id);
                        return;
                    }
                    start
                }
                Err(err) => {
                    if qr_result_is_stale(&core.qr_generation, generation, &token) {
                        return;
                    }
                    let message = err.to_string();
                    core.update_state(|state| {
                        state.qr_session_id = None;
                        state.qr_state = Some(QrLoginState::Error {
                            message: message.clone(),
                        });
                        set_last_error(state, message.clone());
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::LoginResult(LoginResponse::Error {
                        message: message.clone(),
                    }));
                    core.toast(ToastKind::Error, message);
                    return;
                }
            };
            let session_id = start.session_id.clone();
            let initial = QrLoginState::Waiting {
                challenge_url: start.challenge_url.clone(),
            };
            core.update_state(|state| {
                state.qr_session_id = Some(session_id.clone());
                state.qr_state = Some(initial);
            });
            core.emit(Event::StateChanged);

            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tokio::time::sleep(QR_POLL_INTERVAL) => {}
                }
                if qr_result_is_stale(&core.qr_generation, generation, &token) {
                    break;
                }
                let status = core.engine.qr_status(&session_id);
                let changed = {
                    let guard = read_lock(&core.shared);
                    guard.qr_session_id.as_deref() != Some(session_id.as_str())
                        || guard.qr_state.as_ref() != Some(&status)
                };
                if changed {
                    core.update_state(|state| {
                        state.qr_session_id = Some(session_id.clone());
                        state.qr_state = Some(status.clone());
                    });
                    core.emit(Event::StateChanged);
                }
                if !status.is_terminal() {
                    continue;
                }
                match status {
                    QrLoginState::Approved { account } => {
                        let saved = core.engine.saved_accounts();
                        let idling = core.engine.get_idling_status();
                        let unlocker_state = core.unlocker.get_state();
                        let farmer_state = core.farmer.get_state();
                        let account_for_event = account.clone();
                        core.invalidate_account_scoped_tasks();
                        core.update_state(|state| {
                            apply_account_change(state, Some(account), saved);
                            state.idling = idling;
                            state.timed_unlocker = unlocker_state;
                            state.card_farmer = farmer_state;
                            state.last_error = None;
                        });
                        core.emit(Event::StateChanged);
                        core.emit(Event::LoginResult(LoginResponse::Authenticated {
                            account: account_for_event,
                        }));
                        core.start_refresh_library(false);
                    }
                    QrLoginState::Expired { message } => {
                        core.toast(ToastKind::Warning, message);
                    }
                    QrLoginState::Error { message } => {
                        core.update_state(|state| {
                            set_last_error(state, message.clone());
                        });
                        core.emit(Event::StateChanged);
                        core.toast(ToastKind::Error, message.clone());
                        core.emit(Event::LoginResult(LoginResponse::Error { message }));
                    }
                    QrLoginState::Waiting { .. } | QrLoginState::Scanned { .. } => {}
                }
                break;
            }
        });
    }

    fn qr_begin_in_flight(&self) -> bool {
        let state = self.snapshot();
        if state.qr_session_id.is_some() || state.qr_state.is_some() {
            return false;
        }
        let guard = lock_mutex(&self.qr_cancel);
        guard.as_ref().is_some_and(|token| !token.is_cancelled())
    }

    fn invalidate_qr_login(&self) {
        let current = self.snapshot();
        let current_id = current
            .qr_session_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        if let Some(id) = current_id {
            self.engine.cancel_qr_login(id);
        }
        self.qr_generation.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = lock_mutex(&self.qr_cancel);
            if let Some(token) = guard.take() {
                token.cancel();
            }
        }
        if current.qr_session_id.is_some() || current.qr_state.is_some() {
            self.update_state(|state| {
                state.qr_session_id = None;
                state.qr_state = None;
            });
            self.emit(Event::StateChanged);
        }
    }

    fn handle_cancel_qr_login(&self, session_id: &str) {
        let trimmed = session_id.trim();
        let current = self.snapshot();
        let current_id = current
            .qr_session_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        if !should_cancel_qr_session(trimmed, current_id, self.qr_begin_in_flight()) {
            return;
        }
        let engine_session = if trimmed.is_empty() {
            current_id
        } else {
            Some(trimmed)
        };
        if let Some(id) = engine_session {
            self.engine.cancel_qr_login(id);
        }
        self.qr_generation.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = lock_mutex(&self.qr_cancel);
            if let Some(token) = guard.take() {
                token.cancel();
            }
        }
        if current.qr_session_id.is_some() || current.qr_state.is_some() {
            self.update_state(|state| {
                state.qr_session_id = None;
                state.qr_state = None;
            });
            self.emit(Event::StateChanged);
        }
    }

    fn clear_guard_state(&self) {
        let current = self.snapshot();
        if current.guard_prompt.is_none() && current.guard_pending_id.is_none() {
            return;
        }
        self.update_state(|state| {
            state.guard_prompt = None;
            state.guard_pending_id = None;
        });
        self.emit(Event::StateChanged);
    }

    fn handle_login_credentials(self: &Arc<Self>, username: String, password: String) {
        self.clear_last_error();
        self.invalidate_qr_login();
        let generation = self.guard_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.clear_guard_state();
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let response = core
                .engine
                .login_with_credentials(&username, &password)
                .await;
            if core.guard_generation.load(Ordering::SeqCst) != generation {
                return;
            }
            core.apply_login_response(response, false);
        });
    }

    fn handle_submit_guard_code(self: &Arc<Self>, pending_id: String, code: Option<String>) {
        self.clear_last_error();
        let generation = self.guard_generation.load(Ordering::SeqCst);
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let response = core
                .engine
                .submit_guard_code(&pending_id, code.as_deref())
                .await;
            if core.guard_generation.load(Ordering::SeqCst) != generation {
                return;
            }
            core.apply_login_response(response, true);
        });
    }

    fn handle_cancel_guard(self: &Arc<Self>, pending_id: &str) {
        let current = self.snapshot();
        let matches_current = match current.guard_pending_id.as_deref() {
            Some(id) => id == pending_id,
            None => true,
        };
        if matches_current {
            self.guard_generation.fetch_add(1, Ordering::SeqCst);
            self.clear_guard_state();
        }
        let core = Arc::clone(self);
        let pending = pending_id.to_string();
        tokio::spawn(async move {
            let _ = core.engine.cancel_guard_session(&pending).await;
        });
    }

    fn apply_login_response(self: &Arc<Self>, response: LoginResponse, keep_guard_on_error: bool) {
        match response {
            LoginResponse::Authenticated { account } => {
                let saved = self.engine.saved_accounts();
                let idling = self.engine.get_idling_status();
                let unlocker_state = self.unlocker.get_state();
                let farmer_state = self.farmer.get_state();
                let account_for_event = account.clone();
                self.invalidate_account_scoped_tasks();
                self.update_state(|state| {
                    apply_account_change(state, Some(account), saved);
                    state.guard_prompt = None;
                    state.guard_pending_id = None;
                    state.last_error = None;
                    state.idling = idling;
                    state.timed_unlocker = unlocker_state;
                    state.card_farmer = farmer_state;
                });
                self.emit(Event::StateChanged);
                self.emit(Event::LoginResult(LoginResponse::Authenticated {
                    account: account_for_event,
                }));
                self.start_refresh_library(false);
            }
            LoginResponse::GuardRequired {
                pending_id,
                guard_kind,
                hint,
            } => {
                let sequence = self.guard_sequence.fetch_add(1, Ordering::SeqCst) + 1;
                let prompt = GuardPrompt {
                    guard_kind: guard_kind.clone(),
                    hint: hint.clone(),
                    sequence,
                };
                self.update_state(|state| {
                    state.guard_prompt = Some(prompt);
                    state.guard_pending_id = Some(pending_id.clone());
                });
                self.emit(Event::StateChanged);
                self.emit(Event::LoginResult(LoginResponse::GuardRequired {
                    pending_id,
                    guard_kind,
                    hint,
                }));
            }
            LoginResponse::Error { message } => {
                if !keep_guard_on_error {
                    self.update_state(|state| {
                        state.guard_prompt = None;
                        state.guard_pending_id = None;
                        set_last_error(state, message.clone());
                    });
                    self.emit(Event::StateChanged);
                } else {
                    self.update_state(|state| {
                        set_last_error(state, message.clone());
                    });
                    self.emit(Event::StateChanged);
                }
                self.toast(ToastKind::Error, message.clone());
                self.emit(Event::LoginResult(LoginResponse::Error { message }));
            }
        }
    }

    fn handle_refresh_local_accounts(&self) {
        let local_accounts = self.local_steam.local_account_candidates();
        let installed = self.local_steam.is_steam_installed();
        let running = self.local_steam.is_steam_running();
        self.update_state(|state| {
            state.local_accounts = local_accounts.clone();
            state.is_steam_installed = installed;
            state.is_steam_running = running;
        });
        self.emit(Event::LocalAccountsLoaded(local_accounts));
        self.emit(Event::StateChanged);
    }

    fn invalidate_account_scoped_tasks(&self) {
        invalidate_generations(&self.library_generation, &self.sam_generation);
    }

    fn prepare_for_account_change(&self) {
        self.guard_generation.fetch_add(1, Ordering::SeqCst);
        self.clear_guard_state();
        self.invalidate_qr_login();
        self.invalidate_account_scoped_tasks();
    }

    fn on_account_authenticated(self: &Arc<Self>, profile: AccountProfile) {
        let saved = self.engine.saved_accounts();
        let idling = self.engine.get_idling_status();
        let unlocker_state = self.unlocker.get_state();
        let farmer_state = self.farmer.get_state();
        self.invalidate_account_scoped_tasks();
        self.update_state(|state| {
            apply_account_change(state, Some(profile), saved);
            state.idling = idling;
            state.timed_unlocker = unlocker_state;
            state.card_farmer = farmer_state;
            state.last_error = None;
        });
        self.emit(Event::StateChanged);
        self.start_refresh_library(false);
    }

    fn handle_select_local_account(self: &Arc<Self>, steam_id: String) {
        self.clear_last_error();
        self.prepare_for_account_change();
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let _ = core.unlocker.stop().await;
            let _ = core.farmer.stop().await;
            match core.engine.select_local_account(Some(&steam_id)).await {
                Ok(profile) => core.on_account_authenticated(profile),
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_switch_account(self: &Arc<Self>, key: String) {
        self.clear_last_error();
        self.prepare_for_account_change();
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let _ = core.unlocker.stop().await;
            let _ = core.farmer.stop().await;
            match core.engine.switch_account(&key).await {
                Ok(profile) => core.on_account_authenticated(profile),
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_logout(self: &Arc<Self>, key: Option<String>) {
        self.clear_last_error();
        self.prepare_for_account_change();
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let _ = core.unlocker.stop().await;
            let _ = core.farmer.stop().await;
            let key_ref = key.as_deref().filter(|value| !value.trim().is_empty());
            match core.engine.logout_account(key_ref).await {
                Ok(profile) => core.finish_logout(profile),
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn finish_logout(self: &Arc<Self>, profile: Option<AccountProfile>) {
        let saved = self.engine.saved_accounts();
        let idling = self.engine.get_idling_status();
        let unlocker_state = self.unlocker.get_state();
        let farmer_state = self.farmer.get_state();
        let has_account = profile.is_some();
        self.invalidate_account_scoped_tasks();
        self.update_state(|state| {
            apply_account_change(state, profile, saved);
            state.idling = idling;
            state.timed_unlocker = unlocker_state;
            state.card_farmer = farmer_state;
            state.last_error = None;
        });
        self.emit(Event::StateChanged);
        if has_account {
            self.start_refresh_library(false);
        }
    }

    fn handle_remove_saved_account(self: &Arc<Self>, key: String) {
        self.clear_last_error();
        let current = self.snapshot();
        let is_active = current
            .active_account
            .as_ref()
            .is_some_and(|account| account.key.eq_ignore_ascii_case(&key))
            || self
                .storage
                .active_account_key()
                .is_some_and(|active| active.eq_ignore_ascii_case(&key));
        let core = Arc::clone(self);
        if is_active {
            self.prepare_for_account_change();
            tokio::spawn(async move {
                let _ = core.unlocker.stop().await;
                let _ = core.farmer.stop().await;
                match core.engine.logout_account(Some(&key)).await {
                    Ok(profile) => core.finish_logout(profile),
                    Err(err) => core.set_error(err.to_string()),
                }
            });
        } else {
            tokio::spawn(async move {
                match core.storage.remove_account(&key) {
                    Ok(()) => {
                        let saved = core.engine.saved_accounts();
                        core.update_state(|state| {
                            state.saved_accounts = saved;
                        });
                        core.emit(Event::StateChanged);
                    }
                    Err(err) => core.set_error(err.to_string()),
                }
            });
        }
    }
    fn handle_idle_toggle(self: &Arc<Self>, app_id: i32) {
        let core = Arc::clone(self);
        let snapshot = self.snapshot();
        let was_idling = snapshot.idling.active_app_ids.contains(&app_id);
        let lang = snapshot.preferences.language.clone();
        let name = self.resolve_game_name(app_id);
        tokio::spawn(async move {
            match core.engine.toggle_idling_app(app_id).await {
                Ok(status) => {
                    core.update_state(|state| {
                        state.idling = status;
                    });
                    core.emit(Event::StateChanged);
                    let message = if was_idling {
                        idle_stopped_text(&lang, &name)
                    } else {
                        idle_started_text(&lang, &name)
                    };
                    core.toast(ToastKind::Success, message);
                }
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_idle_set(self: &Arc<Self>, app_ids: Vec<i32>) {
        let core = Arc::clone(self);
        let lang = self.language();
        tokio::spawn(async move {
            match core.engine.set_idling_apps(&app_ids).await {
                Ok(status) => {
                    let count = status.active_app_ids.len();
                    core.update_state(|state| {
                        state.idling = status;
                    });
                    core.emit(Event::StateChanged);
                    core.toast(ToastKind::Success, idle_all_started_text(&lang, count));
                }
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_idle_stop_all(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let lang = self.language();
        tokio::spawn(async move {
            match core.engine.stop_all_idling().await {
                Ok(status) => {
                    core.update_state(|state| {
                        state.idling = status;
                    });
                    core.emit(Event::StateChanged);
                    core.toast(ToastKind::Info, idle_stopped_all_text(&lang));
                }
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_idle_rotate_now(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let lang = self.language();
        tokio::spawn(async move {
            match core.engine.rotate_idling_batch_now().await {
                Ok(status) => {
                    let index = status.batch_index;
                    let total = status.batch_count;
                    core.update_state(|state| {
                        state.idling = status;
                    });
                    core.emit(Event::StateChanged);
                    core.toast(ToastKind::Info, batch_rotated_text(&lang, index, total));
                }
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_set_auto_idle(&self, app_ids: &[i32], enabled: bool) {
        match self.engine.set_auto_idle_list(app_ids, enabled) {
            Ok(status) => {
                self.update_state(|state| {
                    state.idling = status;
                });
                self.emit(Event::StateChanged);
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_pin_discord(&self, app_id: Option<i32>) {
        let app_id = app_id.filter(|id| *id > 0);
        let old = self.storage.get_preferences();
        let lang = old.language.clone();
        let resolved_name = app_id.map(|id| self.resolve_game_name(id));
        let result = match app_id {
            Some(id) => self.storage.update_preferences(|prefs| {
                prefs.discord_rpc_enabled = true;
                prefs.discord_rpc_mode = "custom".to_string();
                prefs.discord_rpc_custom_app_id = Some(id);
            }),
            None => self.storage.update_preferences(|prefs| {
                prefs.discord_rpc_mode = "auto".to_string();
                prefs.discord_rpc_custom_app_id = None;
            }),
        };
        match result {
            Ok(updated) => {
                let sanitized = sanitize_preferences(&updated);
                let (web_api_key_set, community_cookies_set) = preferences_secret_flags(&updated);
                self.update_state(|state| {
                    state.preferences = sanitized;
                    state.web_api_key_set = web_api_key_set;
                    state.community_cookies_set = community_cookies_set;
                });
                self.discord.trigger_sync();
                self.emit(Event::StateChanged);
                match app_id {
                    Some(id) => {
                        let name = resolved_name.unwrap_or_else(|| format!("App {id}"));
                        self.toast(ToastKind::Success, discord_pinned_text(&lang, &name));
                    }
                    None => self.toast(ToastKind::Info, discord_unpinned_text(&lang)),
                }
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_load_sam(self: &Arc<Self>, app_id: i32) {
        let core = Arc::clone(self);
        let generation = self.sam_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.update_state(|state| {
            if state.sam.as_ref().is_some_and(|data| data.app_id != app_id) {
                state.sam = None;
            }
            state.sam_loading = true;
            state.sam_result_ok = None;
            state.sam_result_app_id = None;
        });
        self.emit(Event::StateChanged);
        tokio::spawn(async move {
            let result = core.engine.get_sam_data(app_id).await;
            if !generation_matches(&core.sam_generation, generation) {
                return;
            }
            match result {
                Ok(data) => {
                    core.update_state(|state| {
                        state.sam = Some(data.clone());
                        state.sam_loading = false;
                        state.sam_result_ok = None;
                        state.sam_result_app_id = None;
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::SamLoaded {
                        app_id,
                        result: Ok(data),
                    });
                }
                Err(err) => {
                    let message = err.to_string();
                    core.update_state(|state| {
                        state.sam_loading = false;
                        set_last_error(state, message.clone());
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::SamLoaded {
                        app_id,
                        result: Err(message.clone()),
                    });
                    core.toast(ToastKind::Error, message);
                }
            }
        });
    }

    async fn perform_sam_commit(
        &self,
        app_id: i32,
        unlock_ids: &[String],
        lock_ids: &[String],
        stat_updates: &[(String, f64)],
    ) -> Result<GameSamData, String> {
        let mut updated: Option<GameSamData> = None;
        if !unlock_ids.is_empty() || !lock_ids.is_empty() {
            let data = self
                .engine
                .update_sam_achievements(app_id, unlock_ids, lock_ids)
                .await
                .map_err(|err| err.to_string())?;
            updated = Some(data);
        }
        if !stat_updates.is_empty() {
            let data = self
                .engine
                .update_sam_stats(app_id, stat_updates)
                .await
                .map_err(|err| err.to_string())?;
            updated = Some(data);
        }
        updated.ok_or_else(|| "Không có thay đổi nào để lưu.".to_string())
    }

    fn handle_commit_sam(
        self: &Arc<Self>,
        app_id: i32,
        unlock_ids: Vec<String>,
        lock_ids: Vec<String>,
        stat_updates: Vec<(String, f64)>,
    ) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let result = core
                .perform_sam_commit(app_id, &unlock_ids, &lock_ids, &stat_updates)
                .await;
            match result {
                Ok(data) => {
                    core.update_state(|state| {
                        if state
                            .sam
                            .as_ref()
                            .is_none_or(|current| current.app_id == app_id)
                        {
                            state.sam = Some(data.clone());
                        }
                        state.sam_result_ok = Some(true);
                        state.sam_result_app_id = Some(app_id);
                        state.sam_commit_seq = state.sam_commit_seq.wrapping_add(1);
                        state.last_error = None;
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::SamCommitted {
                        app_id,
                        result: Ok(data),
                    });
                    let lang = core.language();
                    core.toast(ToastKind::Success, sam_committed_text(&lang));
                }
                Err(message) => {
                    core.update_state(|state| {
                        state.sam_result_ok = Some(false);
                        state.sam_result_app_id = Some(app_id);
                        state.sam_commit_seq = state.sam_commit_seq.wrapping_add(1);
                        set_last_error(state, message.clone());
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::SamCommitted {
                        app_id,
                        result: Err(message.clone()),
                    });
                    core.toast(ToastKind::Error, message);
                }
            }
        });
    }

    fn handle_reset_sam(self: &Arc<Self>, app_id: i32, reset_stats: bool) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let result = core.engine.reset_sam(app_id, reset_stats).await;
            match result {
                Ok(data) => {
                    core.update_state(|state| {
                        if state
                            .sam
                            .as_ref()
                            .is_none_or(|current| current.app_id == app_id)
                        {
                            state.sam = Some(data.clone());
                        }
                        state.sam_result_ok = Some(true);
                        state.sam_result_app_id = Some(app_id);
                        state.sam_commit_seq = state.sam_commit_seq.wrapping_add(1);
                        state.last_error = None;
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::SamReset {
                        app_id,
                        result: Ok(data),
                    });
                    let lang = core.language();
                    core.toast(ToastKind::Success, sam_committed_text(&lang));
                }
                Err(err) => {
                    let message = err.to_string();
                    core.update_state(|state| {
                        state.sam_result_ok = Some(false);
                        state.sam_result_app_id = Some(app_id);
                        state.sam_commit_seq = state.sam_commit_seq.wrapping_add(1);
                        set_last_error(state, message.clone());
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::SamReset {
                        app_id,
                        result: Err(message.clone()),
                    });
                    core.toast(ToastKind::Error, message);
                }
            }
        });
    }

    fn handle_update_unlocker_config(
        &self,
        queue: Vec<QueuedGameRef>,
        min_sec: i32,
        max_sec: i32,
        idle_while_unlocking: bool,
        skip_hidden: bool,
    ) {
        match self.unlocker.update_config(
            queue,
            min_sec,
            max_sec,
            idle_while_unlocking,
            skip_hidden,
        ) {
            Ok(state) => {
                self.update_state(|snapshot| {
                    snapshot.timed_unlocker = state;
                });
                self.emit(Event::StateChanged);
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_start_unlocker(&self) {
        match self.unlocker.start() {
            Ok(state) => {
                self.update_state(|snapshot| {
                    snapshot.timed_unlocker = state;
                });
                self.emit(Event::StateChanged);
            }
            Err(err) => self.set_error(err.to_string()),
        }
    }

    fn handle_stop_unlocker(self: &Arc<Self>) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let state = core.unlocker.stop().await;
            core.update_state(|snapshot| {
                snapshot.timed_unlocker = state;
            });
            core.emit(Event::StateChanged);
        });
    }

    fn handle_farmer_scan(self: &Arc<Self>) {
        if self.snapshot().farmer_scanning {
            return;
        }
        self.update_state(|state| {
            state.farmer_scanning = true;
        });
        self.emit(Event::StateChanged);
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let state = core.farmer.scan_badge_drops().await;
            core.update_state(|snapshot| {
                snapshot.card_farmer = state;
                snapshot.farmer_scanning = false;
            });
            core.emit(Event::StateChanged);
        });
    }

    fn handle_start_farmer(self: &Arc<Self>) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            match core.farmer.start().await {
                Ok(state) => {
                    core.update_state(|snapshot| {
                        snapshot.card_farmer = state;
                    });
                    core.emit(Event::StateChanged);
                }
                Err(err) => core.set_error(err.to_string()),
            }
        });
    }

    fn handle_stop_farmer(self: &Arc<Self>) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let state = core.farmer.stop().await;
            core.update_state(|snapshot| {
                snapshot.card_farmer = state;
            });
            core.emit(Event::StateChanged);
        });
    }

    fn handle_load_free_games(self: &Arc<Self>, force_refresh: bool) {
        let core = Arc::clone(self);
        let generation = self.free_games_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let lang = self.language();
        self.update_state(|state| {
            state.free_games_loading = true;
        });
        self.emit(Event::StateChanged);
        tokio::spawn(async move {
            let catalog = core.free_games.get_free_events(&lang, force_refresh).await;
            if core.free_games_generation.load(Ordering::SeqCst) != generation {
                return;
            }
            let giveaway_count = catalog.giveaways.len() as i32;
            core.update_state(|state| {
                state.free_catalog = Some(catalog.clone());
                state.free_games_loading = false;
                state.free_giveaway_count = giveaway_count;
            });
            core.emit(Event::StateChanged);
            core.emit(Event::FreeGamesLoaded(Ok(catalog)));
        });
    }

    fn handle_claim_free_game(self: &Arc<Self>, app_id: i32, parent_app_id: Option<i32>) {
        let core = Arc::clone(self);
        self.update_state(|state| {
            state.claiming_app_id = Some(app_id);
        });
        self.emit(Event::StateChanged);
        tokio::spawn(async move {
            match core.engine.claim_free_license(app_id, parent_app_id).await {
                Ok((success, message)) => {
                    core.update_state(|state| {
                        if state.claiming_app_id == Some(app_id) {
                            state.claiming_app_id = None;
                        }
                        state.claim_result_seq = state.claim_result_seq.wrapping_add(1);
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::ClaimResult {
                        app_id,
                        success,
                        message: message.clone(),
                        should_open_store: !success,
                    });
                    let kind = if success {
                        ToastKind::Success
                    } else {
                        ToastKind::Info
                    };
                    core.toast(kind, message);
                    if success {
                        core.start_refresh_library(true);
                    }
                }
                Err(err) => {
                    let message = err.to_string();
                    core.update_state(|state| {
                        if state.claiming_app_id == Some(app_id) {
                            state.claiming_app_id = None;
                        }
                        state.claim_result_seq = state.claim_result_seq.wrapping_add(1);
                        set_last_error(state, message.clone());
                    });
                    core.emit(Event::StateChanged);
                    core.emit(Event::ClaimResult {
                        app_id,
                        success: false,
                        message: message.clone(),
                        should_open_store: true,
                    });
                    core.toast(ToastKind::Error, message);
                }
            }
        });
    }

    fn handle_load_image(
        self: &Arc<Self>,
        key: ImageKey,
        source: ImageSource,
        max_size: (u32, u32),
    ) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let result = core.load_image_result(source, max_size).await;
            core.emit(Event::ImageLoaded { key, result });
        });
    }

    async fn load_image_result(
        &self,
        source: ImageSource,
        max_size: (u32, u32),
    ) -> Result<DecodedImage, String> {
        match source {
            ImageSource::Url(url) => {
                let bytes = fetch_image_bytes(&url, MAX_IMAGE_BYTES).await?;
                decode_resized_rgba(&bytes, max_size)
            }
            ImageSource::Artwork { app_id, kind } => {
                let resolved = self
                    .artwork
                    .resolve(app_id, kind.as_str())
                    .await
                    .ok_or_else(|| "Không tìm thấy ảnh cho trò chơi này.".to_string())?;
                let bytes = match resolved {
                    ArtResolved::LocalFile(path) => {
                        tokio::task::spawn_blocking(move || read_local_image_bounded(&path))
                            .await
                            .map_err(|_| "Không thể đọc tệp ảnh cục bộ.".to_string())??
                    }
                    ArtResolved::Url(url) => fetch_image_bytes(&url, MAX_IMAGE_BYTES).await?,
                };
                decode_resized_rgba(&bytes, max_size)
            }
        }
    }

    fn handle_open_url(&self, url: &str) {
        let trimmed = url.trim();
        let lower = trimmed.to_ascii_lowercase();
        let valid = !trimmed.is_empty()
            && !trimmed.chars().any(char::is_whitespace)
            && (lower.starts_with("http://") || lower.starts_with("https://"))
            && trimmed
                .split_once("://")
                .is_some_and(|(_, rest)| !rest.is_empty());
        if !valid {
            self.set_error("URL không hợp lệ.".to_string());
            return;
        }
        let spawn_result = std::process::Command::new("xdg-open")
            .arg(trimmed)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match spawn_result {
            Ok(child) => {
                let child_slot = Arc::new(StdMutex::new(Some(child)));
                let thread_slot = Arc::clone(&child_slot);
                let thread_result = std::thread::Builder::new()
                    .name("usm-open-url".to_string())
                    .spawn(move || {
                        let child = lock_mutex(&thread_slot).take();
                        if let Some(mut child) = child {
                            let _ = child.wait();
                        }
                    });
                if thread_result.is_err() {
                    let child = lock_mutex(&child_slot).take();
                    if let Some(mut child) = child {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
            }
            Err(_) => {
                self.set_error("Không thể mở liên kết bằng trình duyệt.".to_string());
            }
        }
    }

    async fn shutdown_services(&self) {
        self.qr_generation.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = lock_mutex(&self.qr_cancel);
            if let Some(token) = guard.take() {
                token.cancel();
            }
        }
        let _ = self.unlocker.shutdown().await;
        let _ = self.farmer.shutdown().await;
        self.discord.shutdown().await;
        self.engine.shutdown().await;
        self.artwork.save_cache();
    }
}

fn generation_matches(counter: &AtomicU64, expected: u64) -> bool {
    counter.load(Ordering::SeqCst) == expected
}

fn invalidate_generations(library: &AtomicU64, sam: &AtomicU64) {
    library.fetch_add(1, Ordering::SeqCst);
    sam.fetch_add(1, Ordering::SeqCst);
}

fn qr_result_is_stale(
    qr_generation: &AtomicU64,
    expected_generation: u64,
    token: &CancellationToken,
) -> bool {
    !generation_matches(qr_generation, expected_generation) || token.is_cancelled()
}

fn should_cancel_qr_session(
    requested_session_id: &str,
    current_session_id: Option<&str>,
    begin_in_flight: bool,
) -> bool {
    let requested = requested_session_id.trim();
    if requested.is_empty() {
        !begin_in_flight
    } else {
        current_session_id.map(str::trim) == Some(requested)
    }
}

fn account_identity_changed(old: Option<&AccountProfile>, new: Option<&AccountProfile>) -> bool {
    match (old, new) {
        (Some(old), Some(new)) => !old.key.eq_ignore_ascii_case(&new.key),
        (None, None) => false,
        _ => true,
    }
}

fn read_local_image_bounded(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let metadata =
        std::fs::metadata(path).map_err(|_| "Không thể đọc tệp ảnh cục bộ.".to_string())?;
    if metadata.len() > MAX_IMAGE_BYTES as u64 {
        return Err("Ảnh vượt quá giới hạn dung lượng cho phép.".to_string());
    }
    std::fs::read(path).map_err(|_| "Không thể đọc tệp ảnh cục bộ.".to_string())
}

fn apply_account_change(
    state: &mut AppState,
    new_active: Option<AccountProfile>,
    saved_accounts: Vec<AccountProfile>,
) {
    let changed = account_identity_changed(state.active_account.as_ref(), new_active.as_ref());
    state.active_account = new_active;
    state.saved_accounts = saved_accounts;
    if changed {
        state.games = Arc::new(Vec::new());
        state.games_loading = false;
        state.games_loaded_once = false;
        state.sam = None;
        state.sam_loading = false;
        state.sam_result_ok = None;
        state.sam_result_app_id = None;
    }
}

fn is_english(lang: &str) -> bool {
    lang == "en-US"
}

fn preferences_saved_text(lang: &str) -> &'static str {
    if is_english(lang) {
        "Preferences saved."
    } else {
        "Đã cập nhật tùy chọn cài đặt."
    }
}

fn favorite_added_text(lang: &str) -> &'static str {
    if is_english(lang) {
        "Added to Favorites."
    } else {
        "Đã thêm vào danh sách Yêu thích."
    }
}

fn favorite_removed_text(lang: &str) -> &'static str {
    if is_english(lang) {
        "Removed from Favorites."
    } else {
        "Đã gỡ khỏi danh sách Yêu thích."
    }
}

fn idle_started_text(lang: &str, name: &str) -> String {
    if is_english(lang) {
        format!("Started idling {name}.")
    } else {
        format!("Đã bắt đầu treo {name}.")
    }
}

fn idle_stopped_text(lang: &str, name: &str) -> String {
    if is_english(lang) {
        format!("Stopped idling {name}.")
    } else {
        format!("Đã dừng treo {name}.")
    }
}

fn idle_all_started_text(lang: &str, count: usize) -> String {
    if is_english(lang) {
        format!("Started idling all {count} games!")
    } else {
        format!("Đã bắt đầu treo toàn bộ {count} trò chơi!")
    }
}

fn batch_rotated_text(lang: &str, index: i32, total: i32) -> String {
    if is_english(lang) {
        format!("Switched to idling batch {index}/{total}.")
    } else {
        format!("Đã chuyển sang lô treo game {index}/{total}.")
    }
}

fn idle_stopped_all_text(lang: &str) -> &'static str {
    if is_english(lang) {
        "Stopped all active idling sessions."
    } else {
        "Đã dừng treo toàn bộ trò chơi."
    }
}

fn discord_pinned_text(lang: &str, name: &str) -> String {
    if is_english(lang) {
        format!("Now showcasing \"{name}\" on Discord!")
    } else {
        format!("Đã phát hoạt động đang chơi \"{name}\" lên Discord!")
    }
}

fn discord_unpinned_text(lang: &str) -> &'static str {
    if is_english(lang) {
        "Cleared pinned game on Discord."
    } else {
        "Đã tắt ghim trò chơi cố định trên Discord."
    }
}

fn sam_committed_text(lang: &str) -> &'static str {
    if is_english(lang) {
        "Achievements & statistics synchronized with Steam!"
    } else {
        "Đã đồng bộ thành tựu & thống kê lên Steam thành công!"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AccountProfile, AppPreferences};
    use crate::steam::engine::LoginResponse;
    use crate::ui::images::url_hash;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
    use tokio_util::sync::CancellationToken;

    fn spawn_test_core(dir: &tempfile::TempDir) -> CoreHandle {
        CoreHandle::spawn(CoreConfig {
            data_dir: dir.path().to_path_buf(),
            repaint: Arc::new(|| {}),
            auto_resume: false,
            force_file_vault: true,
        })
    }

    fn wait_ready(core: &CoreHandle) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snapshot = core.snapshot();
            if snapshot.engine_ready {
                assert_eq!(snapshot.last_error_seq, 0, "fresh core error seq must be 0");
                return;
            }
            if let Some(err) = &snapshot.last_error {
                panic!("core initialization failed: {err}");
            }
            assert!(Instant::now() < deadline, "timed out waiting for core init");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn spawn_ready_core(dir: &tempfile::TempDir) -> CoreHandle {
        let core = spawn_test_core(dir);
        wait_ready(&core);
        core
    }

    fn wait_state(
        core: &CoreHandle,
        timeout: Duration,
        mut predicate: impl FnMut(&AppState) -> bool,
    ) {
        let deadline = Instant::now() + timeout;
        loop {
            if predicate(&core.snapshot()) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for state; last_error={:?}",
                core.snapshot().last_error
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_events(
        core: &CoreHandle,
        timeout: Duration,
        predicate: impl Fn(&Event) -> bool,
    ) -> Vec<Event> {
        let deadline = Instant::now() + timeout;
        let mut collected = Vec::new();
        loop {
            collected.extend(core.drain_events());
            if collected.iter().any(&predicate) {
                return collected;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for event; collected={collected:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn quit_and_join(core: &mut CoreHandle) {
        core.request_quit();
        wait_events(core, Duration::from_secs(2), |event| {
            matches!(event, Event::ShutdownComplete)
        });
        wait_state(core, Duration::from_secs(1), |state| {
            state.shutdown_complete
        });
        core.shutdown(Duration::from_secs(2));
    }

    fn read_storage(data_dir: &std::path::Path) -> Storage {
        let vault = SecretVault::open_file_backend(data_dir).expect("open file vault");
        Storage::new(data_dir.to_path_buf(), Arc::new(vault)).expect("open storage")
    }

    #[test]
    fn core_offline_preferences_favorites_auto_idle_and_unlocker_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);

        core.send(Command::UpdatePreferences {
            patch: PreferencesPatch {
                language: Some("en-US".to_string()),
                theme: Some("blue".to_string()),
                ambient_fps: Some(120),
                ambient_intensity: Some(2.0),
                steam_web_api_key: Some(Some("  api-key  ".to_string())),
                steam_session_id_cookie: Some(Some("sid".to_string())),
                steam_login_secure_cookie: Some(Some("secure".to_string())),
                ..PreferencesPatch::default()
            },
        });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.preferences.theme == "blue"
                && state.web_api_key_set
                && state.community_cookies_set
        });
        let events = wait_events(&core, Duration::from_secs(1), |event| {
            matches!(
                event,
                Event::Toast {
                    kind: ToastKind::Success,
                    message,
                    ..
                } if message == "Preferences saved."
            )
        });
        assert!(events
            .iter()
            .any(|event| matches!(event, Event::StateChanged)));

        let snapshot = core.snapshot();
        assert_eq!(snapshot.preferences.language, "en-US");
        assert_eq!(snapshot.preferences.ambient_fps, 60);
        assert_eq!(snapshot.preferences.ambient_intensity, 1.0);
        assert!(snapshot.preferences.steam_web_api_key.is_none());
        assert!(snapshot.preferences.steam_session_id_cookie.is_none());
        assert!(snapshot.preferences.steam_login_secure_cookie.is_none());

        {
            let storage = read_storage(dir.path());
            let saved = storage.get_preferences();
            assert_eq!(saved.theme, "blue");
            assert_eq!(saved.steam_web_api_key.as_deref(), Some("api-key"));
            assert_eq!(saved.steam_session_id_cookie.as_deref(), Some("sid"));
            assert_eq!(saved.steam_login_secure_cookie.as_deref(), Some("secure"));
        }

        core.send(Command::UpdatePreferences {
            patch: PreferencesPatch {
                steam_web_api_key: Some(None),
                steam_session_id_cookie: Some(None),
                steam_login_secure_cookie: Some(None),
                ..PreferencesPatch::default()
            },
        });
        wait_state(&core, Duration::from_secs(1), |state| {
            !state.web_api_key_set && !state.community_cookies_set
        });
        wait_events(&core, Duration::from_secs(1), |event| {
            matches!(
                event,
                Event::Toast {
                    kind: ToastKind::Success,
                    message,
                    ..
                } if message == "Preferences saved."
            )
        });
        {
            let storage = read_storage(dir.path());
            let saved = storage.get_preferences();
            assert!(saved.steam_web_api_key.is_none());
            assert!(saved.steam_session_id_cookie.is_none());
            assert!(saved.steam_login_secure_cookie.is_none());
        }

        core.send(Command::ToggleFavorite { app_id: 42 });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.favorites == vec![42]
        });
        wait_events(&core, Duration::from_secs(1), |event| {
            matches!(
                event,
                Event::Toast {
                    kind: ToastKind::Info,
                    message,
                    ..
                } if message == "Added to Favorites."
            )
        });
        assert_eq!(read_storage(dir.path()).favorites(), vec![42]);

        core.send(Command::ToggleFavorite { app_id: 42 });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.favorites.is_empty()
        });
        wait_events(&core, Duration::from_secs(1), |event| {
            matches!(
                event,
                Event::Toast {
                    kind: ToastKind::Info,
                    message,
                    ..
                } if message == "Removed from Favorites."
            )
        });

        core.send(Command::SetAutoIdle {
            app_ids: vec![10, 20],
            enabled: true,
        });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.idling.auto_idle_app_ids == vec![10, 20] && state.idling.auto_idle_enabled
        });
        assert_eq!(
            read_storage(dir.path()).auto_idle_config(),
            (vec![10, 20], true)
        );

        core.send(Command::UpdateUnlockerConfig {
            queue: vec![QueuedGameRef {
                app_id: 440,
                name: "Team Fortress 2".to_string(),
            }],
            min_sec: 10,
            max_sec: 20,
            idle_while_unlocking: true,
            skip_hidden: true,
        });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.timed_unlocker.interval_min_sec == 10
                && state.timed_unlocker.interval_max_sec == 20
                && state.timed_unlocker.queue.len() == 1
                && state.timed_unlocker.idle_while_unlocking
                && state.timed_unlocker.skip_hidden
        });
        {
            let settings = read_storage(dir.path()).timed_unlocker_settings();
            assert_eq!(settings.interval_min_sec, 10);
            assert_eq!(settings.interval_max_sec, 20);
            assert!(settings.idle_while_unlocking);
            assert!(settings.skip_hidden);
            assert_eq!(settings.queue.len(), 1);
            assert_eq!(settings.queue[0].app_id, 440);
        }

        quit_and_join(&mut core);
    }

    #[test]
    fn core_refresh_library_without_login_returns_empty_games() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);

        core.send(Command::RefreshLibrary { refresh: false });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.games_loaded_once && !state.games_loading
        });
        let snapshot = core.snapshot();
        assert!(snapshot.games.is_empty());
        assert!(snapshot.last_error.is_none());

        quit_and_join(&mut core);
    }

    #[test]
    fn core_credentials_empty_returns_error_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);

        core.send(Command::LoginCredentials {
            username: String::new(),
            password: String::new(),
        });
        let events = wait_events(&core, Duration::from_secs(1), |event| {
            matches!(event, Event::LoginResult(LoginResponse::Error { .. }))
        });
        let message = events
            .iter()
            .find_map(|event| match event {
                Event::LoginResult(LoginResponse::Error { message }) => Some(message.clone()),
                _ => None,
            })
            .expect("error login result");
        assert!(message.contains("tên đăng nhập"));
        let snapshot = core.snapshot();
        assert_eq!(snapshot.last_error.as_deref(), Some(message.as_str()));
        assert!(snapshot.guard_prompt.is_none());
        assert!(snapshot.guard_pending_id.is_none());

        quit_and_join(&mut core);
    }

    #[test]
    fn repeated_identical_login_errors_emit_a_fresh_state_edge() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);

        core.send(Command::LoginCredentials {
            username: String::new(),
            password: String::new(),
        });
        let first_events = wait_events(&core, Duration::from_secs(1), |event| {
            matches!(event, Event::LoginResult(LoginResponse::Error { .. }))
        });
        let first_message = first_events
            .iter()
            .find_map(|event| match event {
                Event::LoginResult(LoginResponse::Error { message }) => Some(message.clone()),
                _ => None,
            })
            .expect("first error login result");
        assert_eq!(
            core.snapshot().last_error.as_deref(),
            Some(first_message.as_str())
        );
        assert_eq!(core.snapshot().last_error_seq, 1);
        // Drop any trailing events so the next assertion only sees the second
        // attempt's emissions.
        let _ = core.drain_events();

        core.send(Command::LoginCredentials {
            username: String::new(),
            password: String::new(),
        });
        let second_events = wait_events(&core, Duration::from_secs(1), |event| {
            matches!(event, Event::LoginResult(LoginResponse::Error { .. }))
        });
        let second_message = second_events
            .iter()
            .find_map(|event| match event {
                Event::LoginResult(LoginResponse::Error { message }) => Some(message.clone()),
                _ => None,
            })
            .expect("second error login result");
        assert_eq!(second_message, first_message);
        let state_changed = second_events
            .iter()
            .filter(|event| matches!(event, Event::StateChanged))
            .count();
        assert!(
            state_changed >= 2,
            "expected clear_last_error + error StateChanged edges, got {second_events:?}"
        );
        assert_eq!(
            core.snapshot().last_error.as_deref(),
            Some(second_message.as_str())
        );
        assert_eq!(core.snapshot().last_error_seq, 2);

        quit_and_join(&mut core);
    }

    #[test]
    fn set_last_error_increments_sequence_even_for_identical_messages() {
        let mut state = AppState::default();
        assert_eq!(state.last_error_seq, 0);
        assert!(state.last_error.is_none());

        set_last_error(&mut state, "same failure".to_string());
        assert_eq!(state.last_error_seq, 1);
        // Clearing emits None without advancing the sequence.
        state.last_error = None;
        assert_eq!(state.last_error_seq, 1);
        set_last_error(&mut state, "same failure".to_string());
        assert_eq!(state.last_error, Some("same failure".to_string()));
        assert_eq!(state.last_error_seq, 2);
    }

    #[test]
    fn core_load_image_rejects_non_http_schemes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);

        for url in ["file:///etc/passwd", "ftp://example.com/a.png"] {
            let key = ImageKey::Remote {
                url_hash: url_hash(url),
            };
            core.send(Command::LoadImage {
                key: key.clone(),
                source: ImageSource::Url(url.to_string()),
                max_size: (64, 64),
            });
            let expected_key = key.clone();
            let predicate_key = key.clone();
            let events = wait_events(&core, Duration::from_secs(1), move |event| {
                matches!(
                    event,
                    Event::ImageLoaded { key: loaded_key, result: Err(_) }
                        if *loaded_key == predicate_key
                )
            });
            assert!(events.iter().any(|event| matches!(
                event,
                Event::ImageLoaded { key: loaded_key, result: Err(_) }
                    if *loaded_key == expected_key
            )));
        }

        quit_and_join(&mut core);
    }

    #[test]
    fn core_long_running_image_fetch_does_not_block_commands_and_shutdown_is_bounded() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("listener addr");
        let done = Arc::new(AtomicBool::new(false));
        let done_thread = Arc::clone(&done);
        let server = std::thread::spawn(move || {
            let mut held: Option<std::net::TcpStream> = None;
            while !done_thread.load(AtomicOrdering::SeqCst) {
                if held.is_none() {
                    if let Ok((stream, _)) = listener.accept() {
                        held = Some(stream);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            drop(held);
        });

        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);
        let slow_url = format!("http://{addr}/slow.png");
        core.send(Command::LoadImage {
            key: ImageKey::Remote {
                url_hash: url_hash(&slow_url),
            },
            source: ImageSource::Url(slow_url),
            max_size: (64, 64),
        });
        std::thread::sleep(Duration::from_millis(60));

        // Core stays responsive while the HTTP image fetch hangs.
        core.send(Command::ToggleFavorite { app_id: 7 });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.favorites == vec![7]
        });
        let pending_events = core.drain_events();
        assert!(!pending_events
            .iter()
            .any(|event| matches!(event, Event::ImageLoaded { .. })));

        let quit_started = Instant::now();
        core.request_quit();
        wait_events(&core, Duration::from_secs(2), |event| {
            matches!(event, Event::ShutdownComplete)
        });
        core.shutdown(Duration::from_secs(2));
        assert!(quit_started.elapsed() < Duration::from_secs(2));
        wait_state(&core, Duration::from_secs(1), |state| {
            state.shutdown_complete
        });

        done.store(true, AtomicOrdering::SeqCst);
        server.join().expect("server thread joins");
    }

    #[test]
    fn core_quit_emits_shutdown_complete_and_joins() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);
        let started = Instant::now();
        core.request_quit();
        wait_events(&core, Duration::from_secs(2), |event| {
            matches!(event, Event::ShutdownComplete)
        });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.shutdown_complete
        });
        core.shutdown(Duration::from_secs(2));
        assert!(started.elapsed() < Duration::from_secs(2));
        // Idempotent second call must not panic.
        core.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn default_app_preferences_are_vi_vn() {
        let prefs = AppPreferences::default();
        assert_eq!(prefs.language, "vi-VN");
        assert_eq!(prefs.ambient_fps, 30);
    }

    #[test]
    fn stale_library_and_sam_results_are_dropped_after_account_invalidation() {
        let library = AtomicU64::new(0);
        let sam = AtomicU64::new(0);
        let library_task = library.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        let sam_task = sam.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        assert!(generation_matches(&library, library_task));
        assert!(generation_matches(&sam, sam_task));

        // Logout/switch/account replacement invalidates both account-scoped
        // generations before apply_account_change clears visible data.
        invalidate_generations(&library, &sam);
        assert!(!generation_matches(&library, library_task));
        assert!(!generation_matches(&sam, sam_task));

        // Results from the new account's tasks still apply.
        let next_library = library.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        let next_sam = sam.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        assert!(generation_matches(&library, next_library));
        assert!(generation_matches(&sam, next_sam));
        assert!(!generation_matches(&library, library_task));
        assert!(!generation_matches(&sam, sam_task));
    }

    #[test]
    fn stale_qr_start_and_poll_results_are_detected() {
        let generation = AtomicU64::new(1);
        let token = CancellationToken::new();
        assert!(!qr_result_is_stale(&generation, 1, &token));

        // Cancelled while start_qr_login() is still connecting.
        token.cancel();
        assert!(qr_result_is_stale(&generation, 1, &token));

        // Superseded by a newer BeginQrLogin generation.
        let fresh_token = CancellationToken::new();
        assert!(qr_result_is_stale(&generation, 0, &fresh_token));
        assert!(!qr_result_is_stale(&generation, 1, &fresh_token));
    }

    #[test]
    fn stale_cancel_qr_for_old_session_is_ignored() {
        // Matching session id always cancels.
        assert!(should_cancel_qr_session("sid-1", Some("sid-1"), false));
        // Late cancel for an old session must not affect a new session.
        assert!(!should_cancel_qr_session("sid-old", Some("sid-2"), false));
        // Empty cancel must not kill a new begin that is still connecting.
        assert!(!should_cancel_qr_session("sid-old", None, true));
        assert!(!should_cancel_qr_session("", None, true));
        // Empty cancel works when no new begin is in flight.
        assert!(should_cancel_qr_session("", Some("sid-1"), false));
        assert!(should_cancel_qr_session("", None, false));
    }

    #[test]
    fn account_identity_change_compares_keys_case_insensitively() {
        let old = AccountProfile {
            key: "steam:1".to_string(),
            ..AccountProfile::default()
        };
        let same = AccountProfile {
            key: "STEAM:1".to_string(),
            ..AccountProfile::default()
        };
        let new = AccountProfile {
            key: "steam:2".to_string(),
            ..AccountProfile::default()
        };
        assert!(!account_identity_changed(Some(&old), Some(&same)));
        assert!(account_identity_changed(Some(&old), Some(&new)));
        assert!(account_identity_changed(Some(&old), None));
        assert!(account_identity_changed(None, Some(&new)));
        assert!(!account_identity_changed(None, None));
    }

    #[test]
    fn core_pin_discord_normalizes_non_positive_app_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut core = spawn_ready_core(&dir);

        core.send(Command::PinDiscord { app_id: Some(5) });
        wait_state(&core, Duration::from_secs(1), |state| {
            state.preferences.discord_rpc_enabled
                && state.preferences.discord_rpc_mode == "custom"
                && state.preferences.discord_rpc_custom_app_id == Some(5)
        });

        for invalid in [Some(0), Some(-7)] {
            core.send(Command::PinDiscord { app_id: invalid });
            wait_state(&core, Duration::from_secs(1), |state| {
                state.preferences.discord_rpc_mode == "auto"
                    && state.preferences.discord_rpc_custom_app_id.is_none()
            });
            // Re-pin so each invalid value is independently cleared.
            core.send(Command::PinDiscord { app_id: Some(9) });
            wait_state(&core, Duration::from_secs(1), |state| {
                state.preferences.discord_rpc_mode == "custom"
                    && state.preferences.discord_rpc_custom_app_id == Some(9)
            });
        }

        quit_and_join(&mut core);
    }
}
