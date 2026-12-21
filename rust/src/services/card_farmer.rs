//! Steam badge card farmer background service.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::models::{
    AppPreferences, CardFarmerState, FarmerActiveGame, FarmerQueuedGame, QueuedGameRef,
};
use crate::services::http::HttpClient;
use crate::steam::engine::{EngineError, SteamEngine};
use crate::storage::Storage;

const BADGE_PAGE_URL: &str = "https://steamcommunity.com/my/badges/?l=english";
const MAX_SCRAPE_PAGES: usize = 5;
const SCRAPE_TIMEOUT: Duration = Duration::from_secs(15);
const RECHECK_INTERVAL_MS: i64 = 5 * 60 * 1000;
const RECHECK_INTERVAL: Duration = Duration::from_secs(5 * 60);
const OVERLAY_SOURCE: &str = "farmer";
const READY_PLAYTIME_HOURS: f64 = 2.0;
const MAX_BATCH_IDLE_GAMES: usize = 24;
const START_SCRAPE_FAILED_MESSAGE: &str =
    "Không thể tải danh sách huy hiệu từ Steam Community. Vui lòng kiểm tra kết nối mạng và cookie.";

#[derive(Debug, Clone, PartialEq)]
enum ScrapeOutcome {
    Completed(Vec<FarmerQueuedGame>),
    Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrapePageAction {
    Continue,
    Completed,
    Aborted,
}

#[derive(Debug, PartialEq)]
enum LoopScrapeDecision {
    Aborted,
    Completed {
        keep_running: bool,
        apps_to_idle: Vec<i32>,
    },
}

/// Background task handle that aborts its task when dropped.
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

    async fn abort_and_join(mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
            let _ = handle.await;
        }
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.abort();
    }
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn drops_remaining_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(\d+)\s+card\s+drops?\s+remaining").expect("valid drops regex")
    })
}

fn gamecards_app_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)/gamecards/(\d+)").expect("valid app id regex"))
}

fn hours_on_record_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)([\d.,]+)\s*hrs\s+on\s+record").expect("valid hours regex"))
}

fn badge_title_marker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)badge_title""#).expect("valid title marker regex"))
}

fn close_div_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)</div>").expect("valid close div regex"))
}

fn span_strip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<span[^>]*>.*?</span>").expect("valid span regex"))
}

fn tag_strip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("valid tag regex"))
}

/// Steam badge card farmer service.
pub struct CardFarmer {
    engine: Arc<SteamEngine>,
    storage: Arc<Storage>,
    http: HttpClient,
    state: Mutex<CardFarmerState>,
    initial_drops: Mutex<HashMap<i32, i32>>,
    cts: Mutex<Option<CancellationToken>>,
    task: Mutex<Option<AbortOnDrop>>,
}

impl CardFarmer {
    pub fn new(engine: Arc<SteamEngine>, storage: Arc<Storage>, http: HttpClient) -> Arc<Self> {
        let prefs = storage.get_preferences();
        let state = CardFarmerState {
            has_community_cookies: has_valid_cookies(&prefs),
            ..CardFarmerState::default()
        };
        Arc::new(Self {
            engine,
            storage,
            http,
            state: Mutex::new(state),
            initial_drops: Mutex::new(HashMap::new()),
            cts: Mutex::new(None),
            task: Mutex::new(None),
        })
    }

    pub fn get_state(&self) -> CardFarmerState {
        let prefs = self.storage.get_preferences();
        let has_cookies = has_valid_cookies(&prefs);
        let mut state = lock_or_recover(&self.state);
        state.has_community_cookies = has_cookies;
        state.clone()
    }

    pub async fn scan_badge_drops(&self) -> CardFarmerState {
        let prefs = self.storage.get_preferences();
        if !has_valid_cookies(&prefs) {
            let mut state = lock_or_recover(&self.state);
            state.has_community_cookies = false;
            return state.clone();
        }

        let outcome = self.scrape_badges_with_drops(&prefs).await;
        let has_cookies_now = has_valid_cookies(&self.storage.get_preferences());

        let mut state = lock_or_recover(&self.state);
        let mut initial = lock_or_recover(&self.initial_drops);
        apply_scan_outcome(&mut state, &mut initial, outcome, has_cookies_now);
        state.clone()
    }

    pub async fn start(self: &Arc<Self>) -> Result<CardFarmerState, EngineError> {
        let prefs = self.storage.get_preferences();
        if !has_valid_cookies(&prefs) {
            return Err(EngineError::Steam(
                "Vui lòng cấu hình cookie sessionid và steamLoginSecure trong Cài đặt để quét huy hiệu Steam Community."
                    .to_string(),
            ));
        }
        if self.engine.active_account().is_none() {
            return Err(EngineError::Steam(
                "Vui lòng đăng nhập tài khoản Steam trước khi chạy Farm thẻ bài.".to_string(),
            ));
        }

        let discovered = start_scrape_result(self.scrape_badges_with_drops(&prefs).await)?;

        let token = CancellationToken::new();
        {
            let mut cts = lock_or_recover(&self.cts);
            if let Some(old) = cts.take() {
                old.cancel();
            }
            *cts = Some(token.clone());
        }
        let old_task = lock_or_recover(&self.task).take();
        if let Some(old_task) = old_task {
            old_task.abort_and_join().await;
        }

        let apps_to_idle = {
            let mut state = lock_or_recover(&self.state);
            let mut initial = lock_or_recover(&self.initial_drops);
            if token.is_cancelled() {
                None
            } else {
                initial.clear();
                for game in &discovered {
                    initial.insert(game.app_id, game.drops_remaining);
                }
                state.has_community_cookies = true;
                state.completed_games.clear();
                state.cards_dropped_this_session = 0;
                if discovered.is_empty() {
                    state.is_running = false;
                    state.active_games.clear();
                    state.queued_games.clear();
                    state.next_check_at_ms = None;
                    Some(Vec::new())
                } else {
                    let now = now_unix_millis();
                    state.is_running = true;
                    state.started_at_ms = now;
                    state.next_check_at_ms = Some(now + RECHECK_INTERVAL_MS);
                    let (active, queued) = partition_active_queued(&discovered, &initial);
                    state.active_games = active;
                    state.queued_games = queued;
                    Some(state.active_games.iter().map(|game| game.app_id).collect())
                }
            }
        };
        let Some(apps_to_idle) = apps_to_idle else {
            if self.rollback_cancelled_start() {
                self.engine
                    .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                    .await;
            }
            return Ok(self.get_state());
        };

        if apps_to_idle.is_empty() {
            if token.is_cancelled() {
                if self.rollback_cancelled_start() {
                    self.engine
                        .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                        .await;
                }
            } else {
                self.engine
                    .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                    .await;
            }
            return Ok(self.get_state());
        }

        if token.is_cancelled() {
            if self.rollback_cancelled_start() {
                self.engine
                    .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                    .await;
            }
            return Ok(self.get_state());
        }

        self.engine
            .set_overlay_idling_apps(OVERLAY_SOURCE, &apps_to_idle)
            .await;

        if token.is_cancelled() {
            if self.rollback_cancelled_start() {
                self.engine
                    .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                    .await;
            }
            return Ok(self.get_state());
        }

        let farmer = Arc::clone(self);
        let loop_token = token.clone();
        let handle = tokio::spawn(async move {
            farmer.run_loop(loop_token).await;
        });
        let cancelled_task = {
            let mut task = lock_or_recover(&self.task);
            if token.is_cancelled() {
                Some(AbortOnDrop::new(handle))
            } else {
                *task = Some(AbortOnDrop::new(handle));
                None
            }
        };
        if let Some(cancelled_task) = cancelled_task {
            cancelled_task.abort_and_join().await;
            if self.rollback_cancelled_start() {
                self.engine
                    .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                    .await;
            }
        }

        Ok(self.get_state())
    }

    fn rollback_cancelled_start(&self) -> bool {
        let safe_to_rollback = {
            let cts = lock_or_recover(&self.cts);
            match cts.as_ref() {
                None => true,
                Some(token) => token.is_cancelled(),
            }
        };
        if !safe_to_rollback {
            return false;
        }
        let mut state = lock_or_recover(&self.state);
        state.is_running = false;
        state.next_check_at_ms = None;
        true
    }

    pub async fn stop(&self) -> CardFarmerState {
        {
            let mut cts = lock_or_recover(&self.cts);
            if let Some(token) = cts.take() {
                token.cancel();
            }
        }
        let old_task = lock_or_recover(&self.task).take();
        if let Some(old_task) = old_task {
            old_task.abort_and_join().await;
        }
        {
            let mut state = lock_or_recover(&self.state);
            if !state.active_games.is_empty() {
                let mut merged = Vec::new();
                let mut seen = HashSet::new();
                for game in state.active_games.drain(..) {
                    if seen.insert(game.app_id) {
                        merged.push(FarmerQueuedGame {
                            app_id: game.app_id,
                            name: game.name,
                            drops_remaining: game.drops_remaining,
                            playtime_hours: game.playtime_hours,
                        });
                    }
                }
                for game in state.queued_games.drain(..) {
                    if seen.insert(game.app_id) {
                        merged.push(game);
                    }
                }
                state.queued_games = merged;
            }
            state.is_running = false;
            state.next_check_at_ms = None;
        }
        self.engine
            .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
            .await;
        self.get_state()
    }

    pub async fn shutdown(&self) {
        self.stop().await;
    }

    async fn run_loop(self: Arc<Self>, ct: CancellationToken) {
        while !ct.is_cancelled() {
            {
                let mut state = lock_or_recover(&self.state);
                state.next_check_at_ms = Some(now_unix_millis() + RECHECK_INTERVAL_MS);
            }
            tokio::select! {
                _ = ct.cancelled() => break,
                _ = tokio::time::sleep(RECHECK_INTERVAL) => {}
            }
            if ct.is_cancelled() {
                break;
            }

            let prefs = self.storage.get_preferences();
            if !has_valid_cookies(&prefs) {
                break;
            }

            let outcome = self.scrape_badges_with_drops(&prefs).await;
            if ct.is_cancelled() {
                break;
            }
            let decision = {
                let mut state = lock_or_recover(&self.state);
                let mut initial = lock_or_recover(&self.initial_drops);
                apply_loop_scrape_outcome(&mut state, &mut initial, outcome)
            };
            match decision {
                LoopScrapeDecision::Aborted => continue,
                LoopScrapeDecision::Completed {
                    keep_running,
                    apps_to_idle,
                } => {
                    self.engine
                        .set_overlay_idling_apps(OVERLAY_SOURCE, &apps_to_idle)
                        .await;
                    if !keep_running {
                        break;
                    }
                }
            }
        }

        if !ct.is_cancelled() {
            self.engine
                .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                .await;
            let mut state = lock_or_recover(&self.state);
            state.is_running = false;
            state.next_check_at_ms = None;
        }
    }

    async fn scrape_badges_with_drops(&self, prefs: &AppPreferences) -> ScrapeOutcome {
        let Some(cookie_header) = build_cookie_header(prefs) else {
            return ScrapeOutcome::Aborted;
        };
        let mut results_by_app: HashMap<i32, FarmerQueuedGame> = HashMap::new();
        let known_name = |app_id: i32| self.engine.get_known_game_name(app_id);
        for page in 1..=MAX_SCRAPE_PAGES {
            let url = badge_page_url(page);
            let page_result = self
                .http
                .get_text_with_cookie(&url, &cookie_header, SCRAPE_TIMEOUT)
                .await;
            let html = match &page_result {
                Ok(html) => Some(html.as_str()),
                Err(_) => None,
            };
            match apply_scrape_page(page, html, &mut results_by_app, &known_name) {
                ScrapePageAction::Continue => {}
                ScrapePageAction::Completed => return finish_scrape(results_by_app),
                ScrapePageAction::Aborted => return ScrapeOutcome::Aborted,
            }
        }
        finish_scrape(results_by_app)
    }
}

fn apply_scrape_page(
    page: usize,
    html: Option<&str>,
    results_by_app: &mut HashMap<i32, FarmerQueuedGame>,
    known_name: &impl Fn(i32) -> String,
) -> ScrapePageAction {
    let Some(html) = html else {
        return ScrapePageAction::Aborted;
    };
    if should_stop_scrape(html) {
        return ScrapePageAction::Aborted;
    }
    for game in parse_badges_html(html, known_name) {
        results_by_app.insert(game.app_id, game);
    }
    if page >= MAX_SCRAPE_PAGES || !has_next_badge_page(html, page + 1) {
        ScrapePageAction::Completed
    } else {
        ScrapePageAction::Continue
    }
}

fn finish_scrape(results_by_app: HashMap<i32, FarmerQueuedGame>) -> ScrapeOutcome {
    let mut games: Vec<FarmerQueuedGame> = results_by_app.into_values().collect();
    sort_farmer_games(&mut games);
    ScrapeOutcome::Completed(games)
}

#[cfg(test)]
fn collect_scraped_pages<'a>(
    pages: impl IntoIterator<Item = Option<&'a str>>,
    known_name: impl Fn(i32) -> String,
) -> ScrapeOutcome {
    let mut results_by_app = HashMap::new();
    for (index, page_html) in pages.into_iter().enumerate() {
        let page = index + 1;
        match apply_scrape_page(page, page_html, &mut results_by_app, &known_name) {
            ScrapePageAction::Continue => {}
            ScrapePageAction::Completed => return finish_scrape(results_by_app),
            ScrapePageAction::Aborted => return ScrapeOutcome::Aborted,
        }
    }
    finish_scrape(results_by_app)
}

fn apply_scan_outcome(
    state: &mut CardFarmerState,
    initial: &mut HashMap<i32, i32>,
    outcome: ScrapeOutcome,
    has_community_cookies: bool,
) {
    match outcome {
        ScrapeOutcome::Aborted => {
            state.has_community_cookies = has_community_cookies;
        }
        ScrapeOutcome::Completed(discovered) => {
            state.has_community_cookies = true;
            if state.is_running {
                reconcile_running_state(state, initial, &discovered);
            } else {
                for game in &discovered {
                    initial.entry(game.app_id).or_insert(game.drops_remaining);
                }
                state.active_games.clear();
                state.queued_games = discovered;
            }
        }
    }
}

fn apply_loop_scrape_outcome(
    state: &mut CardFarmerState,
    initial: &mut HashMap<i32, i32>,
    outcome: ScrapeOutcome,
) -> LoopScrapeDecision {
    match outcome {
        ScrapeOutcome::Aborted => LoopScrapeDecision::Aborted,
        ScrapeOutcome::Completed(discovered) => {
            reconcile_running_state(state, initial, &discovered);
            LoopScrapeDecision::Completed {
                keep_running: state.is_running,
                apps_to_idle: state.active_games.iter().map(|game| game.app_id).collect(),
            }
        }
    }
}

fn start_scrape_result(outcome: ScrapeOutcome) -> Result<Vec<FarmerQueuedGame>, EngineError> {
    match outcome {
        ScrapeOutcome::Completed(games) => Ok(games),
        ScrapeOutcome::Aborted => Err(EngineError::Steam(START_SCRAPE_FAILED_MESSAGE.to_string())),
    }
}

/// Both Steam Community cookies must be present and non-blank.
pub fn has_valid_cookies(prefs: &AppPreferences) -> bool {
    build_cookie_header(prefs).is_some()
}

fn build_cookie_header(prefs: &AppPreferences) -> Option<String> {
    let session_id = prefs.steam_session_id_cookie.as_deref()?.trim();
    let login_secure = prefs.steam_login_secure_cookie.as_deref()?.trim();
    if session_id.is_empty() || login_secure.is_empty() {
        return None;
    }
    Some(format!(
        "sessionid={session_id}; steamLoginSecure={login_secure}; Steam_Language=english"
    ))
}

/// Build the badge page URL. Page 1 is the bare first page, later pages use `&p=N`.
pub fn badge_page_url(page: usize) -> String {
    if page == 1 {
        BADGE_PAGE_URL.to_string()
    } else {
        format!("{BADGE_PAGE_URL}&p={page}")
    }
}

/// Empty/blank pages and Steam login pages end scraping.
pub fn should_stop_scrape(html: &str) -> bool {
    html.trim().is_empty() || html.to_ascii_lowercase().contains("loginform")
}

/// Whether the page has a marker for the next page (`p={next_page}`, case-insensitive).
pub fn has_next_badge_page(html: &str, next_page: usize) -> bool {
    html.to_ascii_lowercase()
        .contains(&format!("p={next_page}"))
}

/// Parse a Steam badges page fragment into deduped, sorted queued games.
pub fn parse_badges_html(html: &str, known_name: impl Fn(i32) -> String) -> Vec<FarmerQueuedGame> {
    let mut results_by_app: HashMap<i32, FarmerQueuedGame> = HashMap::new();
    for block in html.split("badge_row ").skip(1) {
        let Some(drops_remaining) = drops_remaining_re()
            .captures(block)
            .and_then(|captures| captures.get(1))
            .and_then(|matched| matched.as_str().parse::<i32>().ok())
            .filter(|drops| *drops > 0)
        else {
            continue;
        };
        let Some(app_id) = gamecards_app_id_re()
            .captures(block)
            .and_then(|captures| captures.get(1))
            .and_then(|matched| matched.as_str().parse::<i32>().ok())
            .filter(|app_id| *app_id > 0)
        else {
            continue;
        };
        let playtime_hours = hours_on_record_re()
            .captures(block)
            .and_then(|captures| captures.get(1))
            .and_then(|matched| matched.as_str().replace(',', "").parse::<f64>().ok())
            .map(|hours| (hours * 10.0).round_ties_even() / 10.0)
            .unwrap_or(0.0);
        let mut name = extract_badge_title(block);
        if name.trim().is_empty() {
            name = known_name(app_id);
        }
        results_by_app.insert(
            app_id,
            FarmerQueuedGame {
                app_id,
                name,
                drops_remaining,
                playtime_hours,
            },
        );
    }
    let mut games: Vec<FarmerQueuedGame> = results_by_app.into_values().collect();
    sort_farmer_games(&mut games);
    games
}

/// Extract and clean the badge title from a badge row HTML block.
pub fn extract_badge_title(block: &str) -> String {
    let Some(marker) = badge_title_marker_re().find(block) else {
        return String::new();
    };
    let title_start = marker.start();
    let Some(gt_offset) = block[title_start..].find('>') else {
        return String::new();
    };
    let gt_idx = title_start + gt_offset;
    let Some(close_match) = close_div_re().find(&block[gt_idx + 1..]) else {
        return String::new();
    };
    let end_div_idx = gt_idx + 1 + close_match.start();
    let inner = &block[gt_idx + 1..end_div_idx];
    let without_spans = span_strip_re().replace_all(inner, "");
    let without_tags = tag_strip_re().replace_all(&without_spans, "");
    html_decode(&without_tags)
        .replace('\u{00A0}', " ")
        .trim()
        .to_string()
}

fn html_decode(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        let Some(ch) = input[index..].chars().next() else {
            break;
        };
        if ch == '&' {
            if let Some(relative_end) = input[index + 1..].find(';') {
                let entity = &input[index + 1..index + 1 + relative_end];
                if !entity.is_empty() && entity.len() <= 16 && entity.is_ascii() {
                    if let Some(decoded) = decode_html_entity(entity) {
                        output.push(decoded);
                        index += 1 + relative_end + 1;
                        continue;
                    }
                }
            }
        }
        output.push(ch);
        index += ch.len_utf8();
    }
    output
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "nbsp" => Some('\u{00A0}'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "apos" => Some('\''),
        _ => {
            let rest = entity.strip_prefix('#')?;
            let code = if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                rest.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

fn sort_farmer_games(games: &mut [FarmerQueuedGame]) {
    games.sort_by(|a, b| {
        let a_ready = a.playtime_hours >= READY_PLAYTIME_HOURS;
        let b_ready = b.playtime_hours >= READY_PLAYTIME_HOURS;
        b_ready
            .cmp(&a_ready)
            .then_with(|| a.drops_remaining.cmp(&b.drops_remaining))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Pick the active game(s) and the remaining queued games.
pub fn partition_active_queued(
    all: &[FarmerQueuedGame],
    initial: &HashMap<i32, i32>,
) -> (Vec<FarmerActiveGame>, Vec<FarmerQueuedGame>) {
    let mut ready: Vec<&FarmerQueuedGame> = all
        .iter()
        .filter(|game| game.playtime_hours >= READY_PLAYTIME_HOURS)
        .collect();
    ready.sort_by(|a, b| {
        a.drops_remaining.cmp(&b.drops_remaining).then_with(|| {
            b.playtime_hours
                .partial_cmp(&a.playtime_hours)
                .unwrap_or(Ordering::Equal)
        })
    });

    let active_pick: Vec<&FarmerQueuedGame> = if !ready.is_empty() {
        vec![ready[0]]
    } else {
        let mut sorted: Vec<&FarmerQueuedGame> = all.iter().collect();
        sorted.sort_by(|a, b| {
            b.playtime_hours
                .partial_cmp(&a.playtime_hours)
                .unwrap_or(Ordering::Equal)
        });
        sorted.into_iter().take(MAX_BATCH_IDLE_GAMES).collect()
    };

    let active_ids: HashSet<i32> = active_pick.iter().map(|game| game.app_id).collect();
    let active_games = active_pick
        .into_iter()
        .map(|game| FarmerActiveGame {
            app_id: game.app_id,
            name: game.name.clone(),
            drops_remaining: game.drops_remaining,
            initial_drops: initial
                .get(&game.app_id)
                .copied()
                .unwrap_or(game.drops_remaining),
            playtime_hours: game.playtime_hours,
        })
        .collect();
    let queued_games = all
        .iter()
        .filter(|game| !active_ids.contains(&game.app_id))
        .cloned()
        .collect();
    (active_games, queued_games)
}

/// Reconcile a running farmer state with freshly scraped badge drops.
pub fn reconcile_running_state(
    state: &mut CardFarmerState,
    initial_drops: &mut HashMap<i32, i32>,
    fresh: &[FarmerQueuedGame],
) {
    let mut previous: Vec<(i32, String, i32)> = Vec::new();
    let mut seen: HashSet<i32> = HashSet::new();
    for game in &state.active_games {
        if seen.insert(game.app_id) {
            previous.push((game.app_id, game.name.clone(), game.drops_remaining));
        }
    }
    for game in &state.queued_games {
        if seen.insert(game.app_id) {
            previous.push((game.app_id, game.name.clone(), game.drops_remaining));
        }
    }

    let fresh_by_id: HashMap<i32, &FarmerQueuedGame> =
        fresh.iter().map(|game| (game.app_id, game)).collect();

    for (old_app_id, old_name, old_remaining) in previous {
        if let Some(current) = fresh_by_id.get(&old_app_id) {
            if current.drops_remaining < old_remaining {
                state.cards_dropped_this_session += old_remaining - current.drops_remaining;
            }
        } else {
            state.cards_dropped_this_session += old_remaining;
            if state
                .completed_games
                .iter()
                .all(|completed| completed.app_id != old_app_id)
            {
                state.completed_games.push(QueuedGameRef {
                    app_id: old_app_id,
                    name: old_name,
                });
            }
        }
    }

    for game in fresh {
        initial_drops
            .entry(game.app_id)
            .or_insert(game.drops_remaining);
    }

    if fresh.is_empty() {
        state.active_games.clear();
        state.queued_games.clear();
        state.is_running = false;
        state.next_check_at_ms = None;
        return;
    }

    let (active_games, queued_games) = partition_active_queued(fresh, initial_drops);
    state.active_games = active_games;
    state.queued_games = queued_games;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AppPreferences, CardFarmerState, QueuedGameRef};
    use crate::secrets::SecretVault;
    use crate::services::http::HttpClient;
    use crate::services::local_steam::LocalSteam;
    use crate::steam::engine::SteamEngine;
    use crate::storage::Storage;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
    use std::sync::Arc;
    use std::time::Duration;

    struct DropFlag(Arc<AtomicBool>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, AtomicOrdering::SeqCst);
        }
    }

    fn spawn_test_loop(h: &TestHarness) -> (CancellationToken, Arc<AtomicBool>) {
        let token = CancellationToken::new();
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = DropFlag(Arc::clone(&dropped));
        let farmer = Arc::clone(&h.farmer);
        let loop_token = token.clone();
        let handle = tokio::spawn(async move {
            let _flag = flag;
            farmer.run_loop(loop_token).await;
        });
        *lock_or_recover(&h.farmer.cts) = Some(token.clone());
        *lock_or_recover(&h.farmer.task) = Some(AbortOnDrop::new(handle));
        (token, dropped)
    }

    struct TestHarness {
        _dir: tempfile::TempDir,
        storage: Arc<Storage>,
        engine: Arc<SteamEngine>,
        farmer: Arc<CardFarmer>,
    }

    fn harness_with_prefs(configure: impl FnOnce(&mut AppPreferences)) -> TestHarness {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([6u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        storage.update_preferences(configure).unwrap();
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(Arc::clone(&storage), local_steam);
        let farmer = CardFarmer::new(Arc::clone(&engine), Arc::clone(&storage), HttpClient::new());
        TestHarness {
            _dir: dir,
            storage,
            engine,
            farmer,
        }
    }

    fn test_harness() -> TestHarness {
        harness_with_prefs(|_| {})
    }

    fn queued(app_id: i32, name: &str, drops: i32, playtime: f64) -> FarmerQueuedGame {
        FarmerQueuedGame {
            app_id,
            name: name.to_string(),
            drops_remaining: drops,
            playtime_hours: playtime,
        }
    }

    fn active(
        app_id: i32,
        name: &str,
        drops: i32,
        initial: i32,
        playtime: f64,
    ) -> FarmerActiveGame {
        FarmerActiveGame {
            app_id,
            name: name.to_string(),
            drops_remaining: drops,
            initial_drops: initial,
            playtime_hours: playtime,
        }
    }

    #[test]
    fn has_valid_cookies_requires_both_non_blank() {
        let mut prefs = AppPreferences::default();
        assert!(!has_valid_cookies(&prefs));

        prefs.steam_session_id_cookie = Some("session".into());
        assert!(!has_valid_cookies(&prefs));

        prefs.steam_login_secure_cookie = Some("secure".into());
        assert!(has_valid_cookies(&prefs));

        prefs.steam_login_secure_cookie = Some("   \t\n".into());
        assert!(!has_valid_cookies(&prefs));

        prefs.steam_login_secure_cookie = Some("secure".into());
        prefs.steam_session_id_cookie = Some(String::new());
        assert!(!has_valid_cookies(&prefs));

        prefs.steam_session_id_cookie = Some("  \n\t ".into());
        assert!(!has_valid_cookies(&prefs));
    }

    #[test]
    fn build_cookie_header_trims_and_formats_values() {
        let mut prefs = AppPreferences {
            steam_session_id_cookie: Some("  sess  ".into()),
            steam_login_secure_cookie: Some("\tsecure \n".into()),
            ..Default::default()
        };
        assert_eq!(
            build_cookie_header(&prefs).as_deref(),
            Some("sessionid=sess; steamLoginSecure=secure; Steam_Language=english")
        );

        prefs.steam_login_secure_cookie = Some("   ".into());
        assert!(build_cookie_header(&prefs).is_none());

        prefs.steam_login_secure_cookie = None;
        prefs.steam_session_id_cookie = Some("sess".into());
        assert!(build_cookie_header(&prefs).is_none());
    }

    #[test]
    fn extract_badge_title_strips_markup_and_decodes_entities() {
        let block = r#"<div class="badge_title">  Alpha&nbsp;&amp;&nbsp;&quot;Beta&quot; &lt;Gamma&gt; &#65;&#x42; <span class="badge_view_details">View details</span><span>More</span></div>"#;
        assert_eq!(extract_badge_title(block), "Alpha & \"Beta\" <Gamma> AB");

        let multiline =
            "<div class=\"badge_title\">Line <span class=\"x\">\n hidden\n</span>One</div>";
        assert_eq!(extract_badge_title(multiline), "Line One");

        let raw_nbsp = "<div class=\"badge_title\">Raw\u{00A0}Space</div>";
        assert_eq!(extract_badge_title(raw_nbsp), "Raw Space");

        let uppercase_marker = "<div class=\"Badge_Title\">Case</div>";
        assert_eq!(extract_badge_title(uppercase_marker), "Case");

        assert_eq!(extract_badge_title("<div>no marker</div>"), "");
        assert_eq!(
            extract_badge_title("<div class=\"badge_title\">no close"),
            ""
        );
        assert_eq!(
            extract_badge_title("<div class=\"badge_title\">&amp;lt; &unknown; &#xZZ;</div>"),
            "&lt; &unknown; &#xZZ;"
        );
    }

    #[test]
    fn parse_badges_html_parses_dedup_sorts_and_skips_invalid() {
        let html = r#"
<div class="badge_row ">
  <div class="badge_title">Alpha &amp; Co</div>
  <div class="badge_stats">1,234.56 hrs on record</div>
  <span>2 card drops remaining</span>
  <a href="https://steamcommunity.com/gamecards/100">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">Beta <span class="badge_view_details">View details</span></div>
  <div>2.0 hrs on record</div>
  <span>1 card drop remaining</span>
  <a href="/gamecards/200">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">Comma Game</div>
  <div>1,234.56 hrs on record</div>
  <span>5 card drops remaining</span>
  <a href="/gamecards/150">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title"></div>
  <span>3 card drops remaining</span>
  <a href="/gamecards/300">cards</a>
</div>
<div class="badge_row ">
  <div>1.25 hrs on record</div>
  <span>9 card drops remaining</span>
  <a href="/gamecards/160">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">Alpha Later</div>
  <span>1 card drops remaining</span>
  <a href="/gamecards/100">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">Zero Drops</div>
  <span>0 card drops remaining</span>
  <a href="/gamecards/400">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">Zero App</div>
  <span>2 card drops remaining</span>
  <a href="/gamecards/0">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">No Drops</div>
  <a href="/gamecards/500">cards</a>
</div>
<div class="badge_row ">
  <div class="badge_title">Bad App</div>
  <span>2 card drops remaining</span>
  <a href="/gamecards/abc">cards</a>
</div>
"#;

        let games = parse_badges_html(html, |app_id| format!("Known {app_id}"));
        let ids: Vec<i32> = games.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![200, 150, 100, 300, 160]);

        assert_eq!(games[0].name, "Beta");
        assert_eq!(games[0].drops_remaining, 1);
        assert_eq!(games[0].playtime_hours, 2.0);

        assert_eq!(games[1].name, "Comma Game");
        assert_eq!(games[1].drops_remaining, 5);
        assert!((games[1].playtime_hours - 1234.6).abs() < 1e-9);

        // Later duplicate appId wins.
        assert_eq!(games[2].name, "Alpha Later");
        assert_eq!(games[2].drops_remaining, 1);
        assert_eq!(games[2].playtime_hours, 0.0);

        // Empty/missing title falls back to known_name.
        assert_eq!(games[3].name, "Known 300");
        assert_eq!(games[3].drops_remaining, 3);
        assert_eq!(games[3].playtime_hours, 0.0);

        assert_eq!(games[4].name, "Known 160");
        assert_eq!(games[4].drops_remaining, 9);
        // 1.25 rounds ties-to-even to 1.2.
        assert!((games[4].playtime_hours - 1.2).abs() < 1e-9);
    }

    #[test]
    fn parse_badges_html_sorts_same_ready_and_drops_by_name_case_insensitive() {
        let html = r#"
<div class="badge_row "><div class="badge_title">banana</div><span>1 card drops remaining</span><a href="/gamecards/1">x</a></div>
<div class="badge_row "><div class="badge_title">Apple</div><span>1 card drops remaining</span><a href="/gamecards/2">x</a></div>
<div class="badge_row "><div class="badge_title">Cherry</div><span>1 card drops remaining</span><a href="/gamecards/3">x</a></div>
"#;
        let games = parse_badges_html(html, |app_id| format!("Known {app_id}"));
        assert_eq!(
            games.iter().map(|g| g.app_id).collect::<Vec<_>>(),
            vec![2, 1, 3]
        );
    }

    #[test]
    fn partition_prefers_one_ready_game_lowest_drops_then_highest_playtime() {
        let all = vec![
            queued(1, "A", 2, 5.0),
            queued(2, "B", 1, 3.0),
            queued(3, "C", 1, 4.0),
            queued(4, "D", 1, 1.0),
        ];
        let mut initial = HashMap::new();
        initial.insert(3, 8);
        initial.insert(1, 6);

        let (active_games, queued_games) = partition_active_queued(&all, &initial);
        assert_eq!(active_games.len(), 1);
        assert_eq!(active_games[0].app_id, 3);
        assert_eq!(active_games[0].drops_remaining, 1);
        assert_eq!(active_games[0].initial_drops, 8);
        assert_eq!(active_games[0].playtime_hours, 4.0);
        assert_eq!(
            queued_games.iter().map(|g| g.app_id).collect::<Vec<_>>(),
            vec![1, 2, 4]
        );
    }

    #[test]
    fn partition_batches_up_to_24_highest_playtime_when_no_ready_game() {
        let mut all = Vec::new();
        for i in 1..=26 {
            all.push(queued(i, &format!("Game {i}"), 1, f64::from(i) * 0.05));
        }
        let initial = HashMap::new();
        let (active_games, queued_games) = partition_active_queued(&all, &initial);

        assert_eq!(active_games.len(), 24);
        assert_eq!(active_games[0].app_id, 26);
        assert_eq!(active_games[0].initial_drops, 1);
        assert_eq!(active_games[23].app_id, 3);
        let active_ids: Vec<i32> = active_games.iter().map(|g| g.app_id).collect();
        assert_eq!(active_ids, (3..=26).rev().collect::<Vec<_>>());
        // Queued keeps the original/all input order.
        assert_eq!(
            queued_games.iter().map(|g| g.app_id).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn reconcile_running_state_updates_drops_completed_and_initial_map() {
        let mut state = CardFarmerState {
            is_running: true,
            started_at_ms: 1000,
            has_community_cookies: true,
            active_games: vec![active(1, "Alpha", 3, 5, 0.5), active(2, "Beta", 2, 2, 0.5)],
            queued_games: vec![queued(3, "Gamma", 4, 0.5), queued(1, "Duplicate", 99, 0.5)],
            completed_games: vec![QueuedGameRef {
                app_id: 9,
                name: "Old".into(),
            }],
            cards_dropped_this_session: 1,
            next_check_at_ms: Some(123_456),
        };
        let mut initial = HashMap::new();
        initial.insert(1, 5);
        initial.insert(3, 10);

        let fresh = vec![
            queued(1, "Alpha", 1, 2.5),
            queued(3, "Gamma", 6, 0.5),
            queued(4, "Delta", 2, 0.5),
        ];
        reconcile_running_state(&mut state, &mut initial, &fresh);

        // Active delta (3 -> 1) = 2; missing Beta adds old 2; initial 1 -> 3 + 2 = 5.
        // Gamma drops increased (4 -> 6) so no delta.
        assert_eq!(state.cards_dropped_this_session, 5);
        assert_eq!(
            state
                .completed_games
                .iter()
                .map(|g| (g.app_id, g.name.as_str()))
                .collect::<Vec<_>>(),
            vec![(9, "Old"), (2, "Beta")]
        );
        assert!(state.is_running);
        assert_eq!(state.next_check_at_ms, Some(123_456));

        // Fresh is non-empty: re-partitioned. App 1 is ready and is the only active.
        assert_eq!(state.active_games.len(), 1);
        assert_eq!(state.active_games[0].app_id, 1);
        assert_eq!(state.active_games[0].drops_remaining, 1);
        assert_eq!(state.active_games[0].initial_drops, 5);
        assert_eq!(
            state
                .queued_games
                .iter()
                .map(|g| g.app_id)
                .collect::<Vec<_>>(),
            vec![3, 4]
        );
        assert_eq!(state.queued_games[0].drops_remaining, 6);
        assert_eq!(state.queued_games[1].drops_remaining, 2);

        // initial_drops try_add: existing entries are preserved, new app 4 is added.
        assert_eq!(initial.get(&1), Some(&5));
        assert_eq!(initial.get(&3), Some(&10));
        assert_eq!(initial.get(&4), Some(&2));
        assert_eq!(initial.len(), 3);
    }

    #[test]
    fn reconcile_running_state_fresh_empty_completes_and_resets() {
        let mut state = CardFarmerState {
            is_running: true,
            started_at_ms: 77,
            has_community_cookies: true,
            active_games: vec![active(1, "Alpha", 4, 4, 0.5)],
            queued_games: vec![queued(2, "Beta", 3, 0.5)],
            completed_games: vec![QueuedGameRef {
                app_id: 2,
                name: "Beta".into(),
            }],
            cards_dropped_this_session: 5,
            next_check_at_ms: Some(999),
        };
        let mut initial = HashMap::new();

        reconcile_running_state(&mut state, &mut initial, &[]);

        // Missing active/queued add their old drops; completed is deduped.
        assert_eq!(state.cards_dropped_this_session, 12);
        assert_eq!(
            state
                .completed_games
                .iter()
                .map(|g| g.app_id)
                .collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(
            state
                .completed_games
                .iter()
                .filter(|g| g.app_id == 2)
                .count(),
            1
        );
        assert!(state.active_games.is_empty());
        assert!(state.queued_games.is_empty());
        assert!(!state.is_running);
        assert_eq!(state.next_check_at_ms, None);
        assert_eq!(state.started_at_ms, 77);
        assert!(state.has_community_cookies);
        assert!(initial.is_empty());
    }

    #[test]
    fn card_farmer_new_and_get_state_track_cookie_preferences() {
        let h = test_harness();
        {
            let raw = lock_or_recover(&h.farmer.state);
            assert!(!raw.has_community_cookies);
            assert!(!raw.is_running);
            assert_eq!(raw.started_at_ms, 0);
            assert_eq!(raw.cards_dropped_this_session, 0);
            assert_eq!(raw.next_check_at_ms, None);
        }
        assert!(!h.farmer.get_state().has_community_cookies);

        h.storage
            .update_preferences(|prefs| {
                prefs.steam_session_id_cookie = Some("s".into());
                prefs.steam_login_secure_cookie = Some("l".into());
            })
            .unwrap();
        assert!(h.farmer.get_state().has_community_cookies);
        assert!(lock_or_recover(&h.farmer.state).has_community_cookies);

        h.storage
            .update_preferences(|prefs| {
                prefs.steam_session_id_cookie = Some("  ".into());
            })
            .unwrap();
        assert!(!h.farmer.get_state().has_community_cookies);
        assert!(!lock_or_recover(&h.farmer.state).has_community_cookies);

        // `new` initializes the cookie flag from preferences.
        let with_cookies = harness_with_prefs(|prefs| {
            prefs.steam_session_id_cookie = Some("sess".into());
            prefs.steam_login_secure_cookie = Some("secure".into());
        });
        assert!(lock_or_recover(&with_cookies.farmer.state).has_community_cookies);
        assert!(with_cookies.farmer.get_state().has_community_cookies);
    }

    #[tokio::test]
    async fn scan_badge_drops_without_cookies_skips_network() {
        let h = test_harness();
        let state = tokio::time::timeout(Duration::from_secs(1), h.farmer.scan_badge_drops())
            .await
            .expect("scan must return without network when cookies are missing");
        assert!(!state.has_community_cookies);
        assert!(!state.is_running);
        assert!(state.active_games.is_empty());
        assert!(state.queued_games.is_empty());
        assert!(!lock_or_recover(&h.farmer.state).has_community_cookies);
    }

    #[tokio::test]
    async fn start_reports_exact_errors_in_order_without_network() {
        let h = test_harness();
        let err = tokio::time::timeout(Duration::from_secs(1), h.farmer.start())
            .await
            .expect("start must fail before any network call")
            .unwrap_err();
        match err {
            EngineError::Steam(message) => assert_eq!(
                message,
                "Vui lòng cấu hình cookie sessionid và steamLoginSecure trong Cài đặt để quét huy hiệu Steam Community."
            ),
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!h.farmer.get_state().is_running);

        // With valid cookies but no active account, the account check fires first.
        h.storage
            .update_preferences(|prefs| {
                prefs.steam_session_id_cookie = Some("sess".into());
                prefs.steam_login_secure_cookie = Some("secure".into());
            })
            .unwrap();
        let err = tokio::time::timeout(Duration::from_secs(1), h.farmer.start())
            .await
            .expect("start must fail before any network call")
            .unwrap_err();
        match err {
            EngineError::Steam(message) => assert_eq!(
                message,
                "Vui lòng đăng nhập tài khoản Steam trước khi chạy Farm thẻ bài."
            ),
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!h.farmer.get_state().is_running);
    }

    #[tokio::test]
    async fn stop_merges_active_into_queued_dedupes_and_clears_overlay() {
        let h = test_harness();
        {
            let mut state = lock_or_recover(&h.farmer.state);
            state.is_running = true;
            state.next_check_at_ms = Some(123);
            state.active_games = vec![active(7, "Seven", 2, 4, 0.5)];
            state.queued_games = vec![
                queued(7, "SevenDuplicate", 9, 0.5),
                queued(8, "Eight", 1, 0.5),
            ];
        }
        h.engine.set_overlay_idling_apps("farmer", &[7]).await;
        assert_eq!(h.engine.get_idling_status().active_app_ids, vec![7]);

        let (token, dropped) = spawn_test_loop(&h);
        tokio::time::sleep(Duration::from_millis(5)).await;
        assert!(!dropped.load(AtomicOrdering::SeqCst));
        assert_ne!(lock_or_recover(&h.farmer.state).next_check_at_ms, Some(123));

        let state = h.farmer.stop().await;
        assert!(token.is_cancelled());
        assert!(dropped.load(AtomicOrdering::SeqCst));
        assert!(lock_or_recover(&h.farmer.cts).is_none());
        assert!(lock_or_recover(&h.farmer.task).is_none());
        assert!(!state.is_running);
        assert_eq!(state.next_check_at_ms, None);
        assert!(state.active_games.is_empty());
        assert_eq!(
            state
                .queued_games
                .iter()
                .map(|g| (g.app_id, g.name.as_str()))
                .collect::<Vec<_>>(),
            vec![(7, "Seven"), (8, "Eight")]
        );
        assert_eq!(state.queued_games[0].drops_remaining, 2);
        assert!(h.engine.get_idling_status().active_app_ids.is_empty());

        let state = h.farmer.stop().await;
        assert_eq!(
            state
                .queued_games
                .iter()
                .map(|g| g.app_id)
                .collect::<Vec<_>>(),
            vec![7, 8]
        );
        assert!(h.engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn shutdown_cancels_stops_state_and_clears_overlay() {
        let h = test_harness();
        {
            let mut state = lock_or_recover(&h.farmer.state);
            state.is_running = true;
            state.next_check_at_ms = Some(555);
            state.active_games = vec![active(11, "Eleven", 1, 1, 2.5)];
        }
        h.engine.set_overlay_idling_apps("farmer", &[11]).await;
        assert_eq!(h.engine.get_idling_status().active_app_ids, vec![11]);

        let (token, dropped) = spawn_test_loop(&h);
        tokio::time::sleep(Duration::from_millis(5)).await;
        assert!(!dropped.load(AtomicOrdering::SeqCst));
        assert_ne!(lock_or_recover(&h.farmer.state).next_check_at_ms, Some(555));

        h.farmer.shutdown().await;
        assert!(token.is_cancelled());
        assert!(dropped.load(AtomicOrdering::SeqCst));
        let state = h.farmer.get_state();
        assert!(!state.is_running);
        assert_eq!(state.next_check_at_ms, None);
        assert!(state.active_games.is_empty());
        assert_eq!(
            state
                .queued_games
                .iter()
                .map(|g| g.app_id)
                .collect::<Vec<_>>(),
            vec![11]
        );
        assert!(h.engine.get_idling_status().active_app_ids.is_empty());
        assert!(lock_or_recover(&h.farmer.cts).is_none());
        assert!(lock_or_recover(&h.farmer.task).is_none());
    }

    #[test]
    fn badge_page_url_builds_expected_urls() {
        assert_eq!(
            badge_page_url(1),
            "https://steamcommunity.com/my/badges/?l=english"
        );
        assert_eq!(
            badge_page_url(2),
            "https://steamcommunity.com/my/badges/?l=english&p=2"
        );
        assert_eq!(
            badge_page_url(5),
            "https://steamcommunity.com/my/badges/?l=english&p=5"
        );
    }

    #[test]
    fn scrape_stop_helpers_detect_login_form_empty_and_next_page_marker() {
        assert!(should_stop_scrape(""));
        assert!(should_stop_scrape("   \n\t "));
        assert!(should_stop_scrape(
            "<html><form id=\"loginForm\"></form></html>"
        ));
        assert!(should_stop_scrape(
            "<HTML><FORM ID=\"LOGINFORM\"></FORM></HTML>"
        ));
        assert!(!should_stop_scrape("<div class=\"badge_row \"></div>"));

        assert!(has_next_badge_page(
            "<a href=\"/my/badges/?l=english&p=2\">Next</a>",
            2
        ));
        assert!(has_next_badge_page("<a href='?P=3'>Next</a>", 3));
        assert!(!has_next_badge_page("<a href='?p=3'>Next</a>", 2));
        assert!(!has_next_badge_page("no pagination", 2));
    }

    #[test]
    fn apply_scrape_page_distinguishes_continue_completed_and_aborted() {
        let known = |app_id: i32| format!("Known {app_id}");
        let row = r#"<div class="badge_row "><div class="badge_title">Alpha</div><span>2 card drops remaining</span><div>1.5 hrs on record</div><a href="/gamecards/10">x</a></div>"#;

        let mut results = HashMap::new();
        assert_eq!(
            apply_scrape_page(1, None, &mut results, &known),
            ScrapePageAction::Aborted
        );
        assert_eq!(
            apply_scrape_page(1, Some("   "), &mut results, &known),
            ScrapePageAction::Aborted
        );
        assert_eq!(
            apply_scrape_page(
                1,
                Some("<form id=\"loginForm\"></form>"),
                &mut results,
                &known
            ),
            ScrapePageAction::Aborted
        );
        assert!(results.is_empty());

        let page_with_next = format!("{row}<a href=\"?l=english&p=2\">2</a>");
        assert_eq!(
            apply_scrape_page(1, Some(&page_with_next), &mut results, &known),
            ScrapePageAction::Continue
        );
        assert_eq!(results.get(&10).unwrap().drops_remaining, 2);
        assert_eq!(results.get(&10).unwrap().playtime_hours, 1.5);

        let page_without_next = format!("{row}<span>end</span>");
        assert_eq!(
            apply_scrape_page(2, Some(&page_without_next), &mut results, &known),
            ScrapePageAction::Completed
        );

        let page_five_with_marker = format!("{row}<a href=\"?p=6\">6</a>");
        assert_eq!(
            apply_scrape_page(5, Some(&page_five_with_marker), &mut results, &known),
            ScrapePageAction::Completed
        );
    }

    #[test]
    fn collect_scraped_pages_discards_partial_on_abort_and_merges_completed() {
        let page1 = r#"<div class="badge_row "><div class="badge_title">One</div><span>2 card drops remaining</span><a href="/gamecards/1">x</a></div><a href="?p=2">2</a>"#;
        let page2 = r#"<div class="badge_row "><div class="badge_title">Two</div><span>1 card drop remaining</span><a href="/gamecards/2">x</a></div>"#;

        let completed = collect_scraped_pages([Some(page1), Some(page2)], |app_id| {
            format!("Known {app_id}")
        });
        match completed {
            ScrapeOutcome::Completed(games) => {
                assert_eq!(
                    games.iter().map(|g| g.app_id).collect::<Vec<_>>(),
                    vec![2, 1]
                );
                assert_eq!(games[0].name, "Two");
                assert_eq!(games[1].name, "One");
            }
            other => panic!("expected completed scraped pages, got {other:?}"),
        }

        let aborted =
            collect_scraped_pages([Some(page1), None], |app_id| format!("Known {app_id}"));
        assert_eq!(aborted, ScrapeOutcome::Aborted);

        let aborted_login = collect_scraped_pages(
            [
                Some(page1),
                Some("<html><form id=\"loginForm\"></form></html>"),
            ],
            |app_id| format!("Known {app_id}"),
        );
        assert_eq!(aborted_login, ScrapeOutcome::Aborted);
    }

    #[test]
    fn scan_aborted_outcome_preserves_running_state_and_initial_drops() {
        let before = CardFarmerState {
            is_running: true,
            started_at_ms: 77,
            has_community_cookies: true,
            active_games: vec![active(1, "Alpha", 3, 5, 2.5)],
            queued_games: vec![queued(2, "Beta", 2, 0.5)],
            completed_games: vec![QueuedGameRef {
                app_id: 9,
                name: "Old".into(),
            }],
            cards_dropped_this_session: 4,
            next_check_at_ms: Some(999),
        };
        let mut state = before.clone();
        let mut initial = HashMap::from([(1, 5), (2, 2)]);
        let initial_before = initial.clone();

        apply_scan_outcome(&mut state, &mut initial, ScrapeOutcome::Aborted, false);

        let mut expected = before.clone();
        expected.has_community_cookies = false;
        assert_eq!(state, expected);
        assert_eq!(initial, initial_before);

        apply_scan_outcome(&mut state, &mut initial, ScrapeOutcome::Aborted, true);
        assert!(state.has_community_cookies);
        assert_eq!(state.active_games, before.active_games);
        assert_eq!(state.queued_games, before.queued_games);
        assert_eq!(state.completed_games, before.completed_games);
        assert_eq!(
            state.cards_dropped_this_session,
            before.cards_dropped_this_session
        );
        assert_eq!(state.is_running, before.is_running);
        assert_eq!(state.next_check_at_ms, before.next_check_at_ms);
        assert_eq!(state.started_at_ms, before.started_at_ms);
        assert_eq!(initial, initial_before);
    }

    #[test]
    fn scan_completed_outcome_updates_queued_and_initial_drops() {
        let mut state = CardFarmerState {
            is_running: false,
            has_community_cookies: false,
            active_games: vec![active(1, "Stale", 1, 1, 2.5)],
            queued_games: vec![queued(1, "Old", 5, 0.5)],
            ..Default::default()
        };
        let mut initial = HashMap::from([(2, 9)]);
        let fresh = vec![queued(2, "New", 3, 0.5), queued(3, "Third", 1, 1.0)];

        apply_scan_outcome(
            &mut state,
            &mut initial,
            ScrapeOutcome::Completed(fresh.clone()),
            false,
        );

        assert!(state.has_community_cookies);
        assert!(!state.is_running);
        assert!(state.active_games.is_empty());
        assert_eq!(state.queued_games, fresh);
        assert_eq!(initial.get(&2), Some(&9));
        assert_eq!(initial.get(&3), Some(&1));
        assert_eq!(initial.len(), 2);
    }

    #[test]
    fn loop_aborted_scrape_preserves_running_state_and_initial_drops() {
        let before = CardFarmerState {
            is_running: true,
            started_at_ms: 55,
            has_community_cookies: true,
            active_games: vec![active(1, "Alpha", 3, 5, 2.5)],
            queued_games: vec![queued(2, "Beta", 2, 0.5)],
            completed_games: vec![],
            cards_dropped_this_session: 2,
            next_check_at_ms: Some(300),
        };
        let mut state = before.clone();
        let mut initial = HashMap::from([(1, 5), (2, 2)]);
        let initial_before = initial.clone();

        let decision = apply_loop_scrape_outcome(&mut state, &mut initial, ScrapeOutcome::Aborted);

        assert_eq!(decision, LoopScrapeDecision::Aborted);
        assert_eq!(state, before);
        assert_eq!(initial, initial_before);
    }

    #[test]
    fn loop_completed_scrape_reconciles_and_stops_on_empty_fresh() {
        let mut state = CardFarmerState {
            is_running: true,
            started_at_ms: 55,
            has_community_cookies: true,
            active_games: vec![active(1, "Alpha", 3, 3, 2.5)],
            queued_games: vec![queued(2, "Beta", 2, 0.5)],
            completed_games: vec![],
            cards_dropped_this_session: 1,
            next_check_at_ms: Some(300),
        };
        let mut initial = HashMap::from([(1, 3), (2, 2)]);
        let fresh = vec![queued(1, "Alpha", 1, 2.5), queued(3, "Gamma", 4, 0.5)];

        let decision =
            apply_loop_scrape_outcome(&mut state, &mut initial, ScrapeOutcome::Completed(fresh));
        assert_eq!(
            decision,
            LoopScrapeDecision::Completed {
                keep_running: true,
                apps_to_idle: vec![1],
            }
        );
        assert_eq!(state.cards_dropped_this_session, 5);
        assert_eq!(state.active_games[0].app_id, 1);
        assert_eq!(state.active_games[0].drops_remaining, 1);
        assert_eq!(
            state
                .queued_games
                .iter()
                .map(|g| g.app_id)
                .collect::<Vec<_>>(),
            vec![3]
        );
        assert!(state.is_running);

        let decision = apply_loop_scrape_outcome(
            &mut state,
            &mut initial,
            ScrapeOutcome::Completed(Vec::new()),
        );
        assert_eq!(
            decision,
            LoopScrapeDecision::Completed {
                keep_running: false,
                apps_to_idle: Vec::new(),
            }
        );
        assert!(!state.is_running);
        assert!(state.active_games.is_empty());
        assert!(state.queued_games.is_empty());
        assert_eq!(state.next_check_at_ms, None);
    }

    #[test]
    fn start_aborted_scrape_maps_to_exact_error_and_completed_passes_through() {
        let err = start_scrape_result(ScrapeOutcome::Aborted).unwrap_err();
        match err {
            EngineError::Steam(message) => assert_eq!(
                message,
                "Không thể tải danh sách huy hiệu từ Steam Community. Vui lòng kiểm tra kết nối mạng và cookie."
            ),
            other => panic!("unexpected error: {other:?}"),
        }

        let games = vec![queued(1, "Alpha", 2, 1.5)];
        let result = start_scrape_result(ScrapeOutcome::Completed(games.clone())).unwrap();
        assert_eq!(result, games);
    }

    #[test]
    fn rollback_cancelled_start_clears_state_only_without_newer_token() {
        let h = test_harness();
        {
            let mut state = lock_or_recover(&h.farmer.state);
            state.is_running = true;
            state.next_check_at_ms = Some(42);
        }
        assert!(h.farmer.rollback_cancelled_start());
        {
            let state = lock_or_recover(&h.farmer.state);
            assert!(!state.is_running);
            assert_eq!(state.next_check_at_ms, None);
        }

        {
            let mut state = lock_or_recover(&h.farmer.state);
            state.is_running = true;
            state.next_check_at_ms = Some(99);
        }
        *lock_or_recover(&h.farmer.cts) = Some(CancellationToken::new());
        assert!(!h.farmer.rollback_cancelled_start());
        {
            let state = lock_or_recover(&h.farmer.state);
            assert!(state.is_running);
            assert_eq!(state.next_check_at_ms, Some(99));
        }

        lock_or_recover(&h.farmer.cts).as_ref().unwrap().cancel();
        assert!(h.farmer.rollback_cancelled_start());
        assert!(!lock_or_recover(&h.farmer.state).is_running);
        assert_eq!(lock_or_recover(&h.farmer.state).next_check_at_ms, None);
    }
}
