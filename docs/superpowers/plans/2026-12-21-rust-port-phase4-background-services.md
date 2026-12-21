# Rust Port — Phase 4: Background Services (Discord RPC, Timed Unlocker, Card Farmer) — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port ba dịch vụ nền headless còn thiếu: Discord Rich Presence (Unix IPC, detectable catalog, 3-tier activity), Timed Achievement Unlocker (queue + random interval + SAM unlock + overlay idling), Card Farmer (scrape badges bằng cookie, partition active/queued, recheck 5 phút, overlay idling), và thêm CLI commands để test/điều khiển.

**Architecture:** Thêm `services/{discord_rpc.rs, timed_unlocker.rs, card_farmer.rs}`, dùng `Arc<SteamEngine>` hiện có (SAM + idling + storage + artwork + known game name) và `HttpClient`; mở rộng `rust/src/bin/usm_cli.rs`. Đây là **Plan 4/5**.

**Tech Stack:** Rust 2021, tokio current_thread, tokio::net::UnixStream, serde_json, regex 1, reqwest 0.13 (via HttpClient), steamkit-rs (không cần thêm protocol mới), tempfile dev.

**Spec:** `docs/superpowers/specs/2026-12-21-rust-port-design.md`

## Global Constraints

- Chỉ sửa trong `rust/`; không sửa `backend/`/`src/`.
- Không Electron/Tauri/WebKitGTK/browser, không HTTP server nội bộ.
- Cookie (`sessionid`, `steamLoginSecure`) và secret không log/print; chỉ gửi trong header Cookie tới steamcommunity.com.
- Message/status tiếng Việt hoặc tiếng Anh theo `prefs.language` khi C# có hai ngôn ngữ (Discord status); các thông báo lỗi tiếng Việt đúng như plan trích.
- Dùng rustup `export PATH="$HOME/.cargo/bin:$PATH"`; không override model subagent; commit trailer `Co-Authored-By: Claude Code <noreply@anthropic.com>`.
- Mỗi task: TDD RED→GREEN, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` sạch; commit trên `feat/rust-port`.
- Ruling 18 vẫn hiệu lực: không chạy live `sam-unlock`/`sam-lock`/`sam-stat`, không claim, không start unlocker/farmer thật lên tài khoản Steam khi chưa có consent; live E2E chỉ kiểm tra lệnh an toàn (status/scan không cookie/config validation) + unit/mock tests.
- Mọi lỗi mạng/IPC/scrape phải degrade an toàn, không panic/treo; timeout rõ ràng (HTTP 15s, Discord IPC connect 400ms/read 3-4s, sleep cancellable).

## Review Focus

1. **Discord IPC/frames:** encode/decode frame 8-byte LE (opcode u32, len u32) + JSON; reject len âm/>256KiB; ping→pong; handshake reject code 4000/ERROR; Unix socket path thử `$XDG_RUNTIME_DIR/discord-ipc-0..9`, flatpak, `/tmp`; reconnect/backoff; disabled → clear activity & wait 60s; stale activity cleared when no target; signature changes + 25s refresh; no panic on broken pipe/JSON.
2. **Unlocker lifecycle:** config clamp min 5..3600, max min..7200, queue dedupe >0; start yêu cầu active account + queue nonempty (exact messages); candidate filter !achieved && !protected && (!skipHidden||!hidden), sort globalPercent desc (None=50); delay random min..=max; overlay idling `"unlocker"` set/clear mọi nhánh; queue game hết candidate bị remove + persist; stop cancel sleep/loop, clear state/overlay; recent unlocks cap 40; lỗi dừng sạch, không leak task.
3. **Card Farmer:** cookie validation; scrape pages 1..5, dừng khi loginForm/empty/non-2xx/không còn `p={page+1}`; regex drops/appid/hours; title strip span/tag/html decode/nbsp; dedupe appId; sort theo playtime>=2; partition (prefer 1 game ≥2h drops thấp nhất else 24 game playtime cao nhất); reconcile drops/completed/cardsDropped; loop 5 phút cancellable; overlay `"farmer"` set/clear; stop merge active→queued; no cookies → no network.
4. **Engine concurrency:** services không giữ lock của engine khi await; overlay/idling calls dùng Arc<SteamEngine>; shutdown dừng tasks; không deadlock với session_gate/sam_gate; không log cookie/token.
5. **CLI/parsing:** exit codes 2/1/0; JSON shape đúng model; auto-resume cho lệnh cần account; lệnh an toàn chạy được khi không có Discord/cookie/network (status/scan graceful).

---

### Task 1: Discord RPC service

**Files:**
- Modify: `rust/src/services/mod.rs` (`pub mod discord_rpc;`)
- Create: `rust/src/services/discord_rpc.rs`
- Test: inline `discord_rpc.rs`

**Interfaces:**
- Consumes: `models::{DiscordRpcStatus}`, `storage::Storage` (`get_preferences`), `steam::engine::SteamEngine` (`get_idling_status`, `get_known_game_name`, `artwork()`), `services::http::HttpClient`, `services::artwork::ArtworkResolver` (`try_get_cached`), `tokio::net::UnixStream`.
- Produces:
  - `pub struct DiscordRpcService` (Arc-friendly; fields private; interior Mutex/Notify/CancellationToken).
  - `pub fn new(http: HttpClient, storage: Arc<Storage>, engine: Arc<SteamEngine>, artwork: Arc<ArtworkResolver>) -> Arc<Self>` — khởi động reconcile loop nếu đang trong tokio runtime (spawn); nếu không runtime, không panic (loop bắt đầu khi gọi `start`? define: new spawns via `tokio::runtime::Handle::try_current`; if none, no loop). Cache detectable load only if `discord_rpc_enabled`.
  - `pub fn trigger_sync(&self)` (wake Notify).
  - `pub fn get_status(&self) -> DiscordRpcStatus` (clone).
  - `pub async fn shutdown(&self)` — cancel loop, send clear activity best-effort (450ms), disconnect socket, join/abort task.
  - `pub const OFFICIAL_STEAM_DISCORD_APP_ID: &str = "1441992353979170936";`
  - Pure testable helpers (pub):
    - `pub fn normalize_title(title: &str) -> String` (keep alphanumeric lowercase).
    - `pub fn encode_frame(opcode: u32, json: &str) -> Vec<u8>` / `pub fn decode_frame(buf: &[u8]) -> Option<(u32, String)>`? Implement frame read/write async helpers with testable header encode/parse: `pub fn encode_frame_header(opcode: u32, len: u32) -> [u8; 8]`, `pub fn parse_frame_header(header: &[u8;8]) -> Option<(u32, usize)>` (reject len > 256*1024; len 0 okay).
    - `pub fn sanitize_discord_image_url(candidate: Option<&str>, app_id: i32) -> String` — must https://; strip `?query`; <=250 chars else fallback `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{appId}/header.jpg`; empty/non-https → fallback.
    - `pub fn clamp_discord_string(input: Option<&str>, fallback: &str) -> String` — trim, fallback if empty, min 2 chars pad space, max 120 chars truncate.
    - `pub fn parse_detectable_catalog(json: &Value) -> (HashMap<i32, String>, HashMap<String, String>)` — array items: id string; name → normTitle; aliases[]; third_party_skus[] distributor "steam" id parse i32 >0 → byApp; byTitle TryAdd semantics (first wins).
    - `pub fn resolve_discord_client_id(by_app: &HashMap<i32,String>, by_title: &HashMap<String,String>, steam_app_id: i32, game_name: &str, custom_client_id: Option<&str>) -> (String, bool)` — custom if all ascii digits len>=17 → (custom,true); by_app → (id,true); by_title norm → (id,true); else (OFFICIAL, false).
    - `pub fn build_activity_payloads(app_id: i32, game_name: &str, details: &str, state: &str, image_url: &str, start_unix_ms: i64, show_button: bool, language: &str) -> Vec<Value>` — 3 tiers exactly C# SendActivityWithMultiTierFallback: tier1 (if show_button) `{type:0, details, state, timestamps:{start: start_unix_ms/1000? C# startUnixMs !!}`: NOTE C# uses `start = startUnixMs` (ms!) and passed startMs from startedAtUnixMs; copy exact C# semantics `timestamps.start = start_unix_ms` (test this), assets {large_image: image_url, large_text: format!("{game_name} (AppID {app_id})")}, buttons [{label: "View on Steam"|"Xem trên Steam", url: "https://store.steampowered.com/app/{app_id}"}]; tier2 same without buttons; tier3 type/details/state/timestamps only. Clamp strings via clamp_discord_string.
    - `pub fn ipc_candidates() -> Vec<PathBuf>` — from `$XDG_RUNTIME_DIR`: `{runtime}/discord-ipc-{0..9}`, `{runtime}/app/com.discordapp.Discord/discord-ipc-{0..9}`; `/tmp/discord-ipc-{0..9}`; also `$TMPDIR/discord-ipc-{0..9}` if set; dedupe preserve order. Test with env lookup helper `ipc_candidates_with(runtime, tmp)` pure.
  - Reconcile behavior port C# `DiscordRpcService`:
    - loop: read prefs; if !enabled: disconnect/clear if pipe; status enabled false connected false message language "Disabled"/"Đang tắt"; wait 60s (wake-able via Notify::notified with timeout).
    - ensure detectable loaded (lazy): if map len>100 && age<5 days skip; else fetch `https://discord.com/api/v9/applications/detectable` timeout 15s via `http.get_json`; parse; if nonempty replace maps + save cache disk `cache/discord_detectable_v1.json` (`fetchedAtUnixSec`, `bySteamAppId`, `byNormTitle`); load cache from disk on first use (best-effort; corrupt ignored).
    - target app id: prefs.discord_rpc_mode=="custom" && custom_app_id>0 → custom; else idling currentBatch.first else idling active.first else none.
    - no target: if pipe connected and last signature != "IDLE_NONE" → send clear activity (SET_ACTIVITY activity null), last_signature="IDLE_NONE"; status enabled true connected=pipe.is_connected active None message ("Waiting for an idling game or pin a specific game" / "Đang chờ treo game (hoặc bấm icon Discord trên thẻ game bất kỳ)"); outcome waiting → wait 3.5s.
    - target: game_name = engine.get_known_game_name(app_id); resolve client id; image url from artwork.try_get_cached(app_id) cover.or(header) sanitized; start_ms = idling.started_at_unix_ms.get(app_id) >0 else fallback_start_ms (init now_ms); connect/handshake if pipe absent or connected_client_id != resolved: try handshake; on failure with custom client id & resolved != OFFICIAL → retry auto id (custom None); if still fail status enabled true connected false active app/name message ("Discord Desktop is not running on this PC." / "Chưa phát hiện ứng dụng Discord Desktop đang mở trên máy." or rejected message) outcome closed backoff [3.5,8,15,30].
    - state_text = prefs.discord_rpc_custom_state non-empty else "Playing on Steam"/"Đang chơi trên Steam"; details = if is_exact {state_text} else {game_name}; secondary = if exact {format!("Steam • AppID {app_id}")} else {state_text}; signature = format!("{client_id}|{app_id}|{details}|{secondary}|{image}|{start_ms}|{show_button}"); if changed or now-last_sent>25s: send payloads tiers with verify (send SET_ACTIVITY frame, read response frame 3s; opcode close → broken; payload contains `"evt":"ERROR"` → rejected try next tier; else accepted); if none accepted → disconnect, status connected false message "Reconnecting to Discord Desktop..."/"Đang kết nối lại Discord Desktop..." outcome closed.
    - else pump pending frames non-blocking (read loop with small timeout/try_read? implement read task or `tokio::time::timeout(1ms)`? simpler: spawn reader task per connection handling PING→PONG and closing sets disconnected flag via Arc<AtomicBool>; loop checks flag). Must reply PONG to PING.
    - status enabled true connected true active id/name message `Showing "{game_name}" on Discord` / `Đang hiển thị "{game_name}" trên Discord`; outcome active/wait 3.5s.
    - On wake Notify: trigger immediate sync; on shutdown cancel.
    - Preserve C# debug lines? no.
- Tests inline:
  - encode/parse header roundtrip + reject oversized/negative; frame encode/decode maybe over `tokio::io::duplex`.
  - normalize/clamp/sanitize URL cases.
  - parse_detectable_catalog fixture with steam sku + aliases + invalid; resolve client id custom/app/title/official.
  - build_activity_payloads show_button true (3 tiers, button label vi/en, start value exact) and false (2 tiers).
  - ipc_candidates_with precedence/env.
  - mock Unix socket test optional if feasible using tempdir socket path injected via internal `ipc_candidates_override`? Keep pure; network/IPC not required in unit tests.
  - ArtworkResolver dependency: `try_get_cached`; engine `artwork()`.

- [ ] Step 1: tests RED `cargo test services::discord_rpc::`.
- [ ] Step 2: implement; full tests/clippy/fmt; commit `feat(rust): add Discord Rich Presence service over Unix IPC` (trailer).

---

### Task 2: Timed Achievement Unlocker service

**Files:**
- Modify: `rust/src/services/mod.rs` (`pub mod timed_unlocker;`)
- Create: `rust/src/services/timed_unlocker.rs`
- Test: inline

**Interfaces:**
- Consumes: `models::{TimedUnlockerState, QueuedGameRef, RecentUnlockItem, SamStatMutation?}`, `steam::engine::{SteamEngine, EngineError}`, `storage::Storage` (`timed_unlocker_settings`, `save_timed_unlocker_settings`, `active_account`), `tokio_util::sync::CancellationToken`, `AbortOnDrop` pattern.
- Produces:
  - `pub struct TimedUnlocker` (field `state: Mutex<TimedUnlockerState>`, `cts: Mutex<Option<CancellationToken>>`, `task: Mutex<Option<AbortOnDrop>>`, engine/storage Arc).
  - `pub fn new(engine: Arc<SteamEngine>, storage: Arc<Storage>) -> Arc<Self>` — load stored settings (intervalMinSec default30, max90, idleWhileUnlocking true, skipHidden false, queue) into state (is_running false, started_at 0, etc.).
  - `pub fn get_state(&self) -> TimedUnlockerState` clone.
  - `pub fn update_config(&self, queue: Vec<QueuedGameRef>, interval_min_sec: i32, interval_max_sec: i32, idle_while_unlocking: bool, skip_hidden: bool) -> TimedUnlockerState` — min = clamp(if <=0 {30} else val, 5, 3600); max = clamp(if <=0 {90} else val, min, 7200); queue clean: filter app_id>0, group by app_id first occurrence, name blank → engine.get_known_game_name(app_id); persist storage.save_timed_unlocker_settings (ignore? return result? C# void; storage save Result → map? keep signature return state and log ignore? Use Result? define returns Result<TimedUnlockerState, EngineError> maybe easier? Plan says C# void; CLI needs error on storage failure; make `pub fn update_config(...) -> Result<TimedUnlockerState, EngineError>`); if not running reset current/next/nextUnlockAt fields; update state.
  - `pub fn start(self: &Arc<Self>) -> Result<TimedUnlockerState, EngineError>` — if active_account none → Err(EngineError::Steam("Vui lòng đăng nhập tài khoản Steam trước khi chạy Mở khóa hẹn giờ.")); if running return clone; if queue empty → Err(EngineError::Steam("Hàng đợi trò chơi đang trống. Vui lòng thêm ít nhất 1 trò chơi.")); cancel old, create token/task spawn `run_loop`; state is_running true started_at_ms now unlocked_this_session 0; return state.
  - `pub fn stop(&self) -> TimedUnlockerState` — cancel token/task; state running false next unlock/current/nextAchievement None; engine.set_overlay_idling_apps("unlocker", &[]) (sync? engine method async `pub async fn set_overlay_idling_apps`; stop is sync returning state; spawn blocking? Cannot await in sync; make stop async? CLI calls async; define `pub async fn stop(&self) -> TimedUnlockerState` and `pub async fn shutdown(&self)`; or stop sync cancels and spawns overlay clear task via runtime handle; simpler async stop. Update plan: `pub async fn stop(&self) -> TimedUnlockerState`; `pub async fn shutdown(&self)`.
  - `pub async fn run_loop(self: Arc<Self>, ct: CancellationToken)` / spawned; behavior port C# `RunTimedUnlockerLoopAsync`:
    - loop not cancelled: read headGame = queue.first clone, flags/min/max; if none break; sam = engine.get_sam_data(head.app_id).await (error → break cleanly); candidates = select_candidates(&sam.achievements, skip_hidden); if empty: lock remove all queue app_id==head, persist via storage (ignore errors), continue; nextAch = candidates[0]; delay_sec = rand_range(min,max) (use getrandom u32 modulo or helper); targetMs = now_ms + delay*1000; overlay = if idle_while {vec![app_id]} else {vec![]}; engine.set_overlay_idling_apps("unlocker", &overlay).await; update state current_app_id/name (sam.game_name or head.name), next_achievement_name, next_unlock_at_ms, remaining_count; cancellable sleep delay; engine.update_sam_achievements(head.app_id, &[next_ach.id.clone()], &[]).await (error → break); unlockedAt now_ms; lock state unlocked_this_session++, remaining_count=max(0,candidates.len-1), recent_unlocks.insert(0, RecentUnlockItem{app_id, game_name, achievement_id, achievement_name, icon_url: next_ach.icon_unlocked, unlocked_at_ms}), truncate 40.
    - finally (on exit): engine.set_overlay_idling_apps("unlocker", &[]).await; if not ct.is_cancelled(): state running false current/next/nextUnlock None.
  - Pure helpers public:
    - `pub fn select_achievement_candidates(achievements: &[AchievementItem], skip_hidden: bool) -> Vec<AchievementItem>` — filter !achieved && !protected_by_server && (!skip_hidden || !hidden); sort by global_percent.unwrap_or(50.0) descending, stable (ties preserve input).
    - `pub fn clean_queue(queue: &[QueuedGameRef], known_name: impl Fn(i32)->String) -> Vec<QueuedGameRef>`.
    - `pub fn clamp_intervals(min_sec: i32, max_sec: i32) -> (i32, i32)`.
    - `pub fn random_delay_secs(min: i32, max: i32) -> u32` (min<=max, result >=min <=max; use getrandom 4 bytes; handle failure fallback min).
    - Tests: candidate filter/sort (protected excluded, hidden skip, global pct None=50 ordering), clamp/defaults, queue dedupe/name fill, random bounds repeatedly, state transitions config; engine-dependent start errors offline (no active → exact; account local? start active via temp storage local account? start checks active_account; can set storage local account active via storage helper, no engine logon needed; then empty queue error? queue nonempty required; test config update persist).
- CLI Task 4 (later): commands `unlocker-config --min N --max N [--idle|--no-idle] [--skip-hidden] --queue app:name?` — simplify config flags: `unlocker-config --min <sec> --max <sec> [--no-idle] [--skip-hidden] <appId...>`; `unlocker-status` (print state; auto ? no account needed? new service loads storage state; just print); `unlocker-start` (auto-resume then start; process would exit killing loop unless hold; for safety CLI start prints state then shutdown? Implement `unlocker-start` prints state and then stops/shutdown? Better single-shot CLI can't run background; for E2E, add `unlocker-hold <seconds>`? Hmm UI Plan 5 holds services. For CLI, `unlocker-start` could run until Ctrl-C? For E2E offline no; implement start then print state then notice? Plan: CLI `unlocker-start --hold <seconds>` default? Keep simple: `unlocker-start [--seconds N]` starts loop, prints state, sleeps N secs (default 0? if no active account it errors before), then stop/shutdown; live writes gated consent; unit tests parse. `unlocker-stop` prints stopped state (from storage state; process new state is not running anyway). Let Task 4 handle.

---

### Task 3: Card Farmer service

**Files:**
- Modify: `rust/src/services/mod.rs` (`pub mod card_farmer;`)
- Create: `rust/src/services/card_farmer.rs`
- Test: inline

**Interfaces:**
- Consumes: `models::{CardFarmerState, FarmerActiveGame, FarmerQueuedGame, QueuedGameRef, AppPreferences}`, `steam::engine::{SteamEngine, EngineError}`, `storage::Storage` (`get_preferences`), `services::http::HttpClient` (`get_text_with_cookie`), regex 1.
- Produces:
  - `pub struct CardFarmer` (engine/storage/http Arc/Clone; state Mutex; initial_drops Mutex<HashMap<i32,i32>>; cts Mutex<Option<CancellationToken>>; task Mutex<Option<AbortOnDrop>>).
  - `pub fn new(engine: Arc<SteamEngine>, storage: Arc<Storage>, http: HttpClient) -> Arc<Self>` — initial state running false has_community_cookies valid cookies check.
  - `pub fn get_state(&self) -> CardFarmerState` update has_community_cookies from prefs.
  - `pub async fn scan_badge_drops(&self) -> CardFarmerState` — if !valid cookies set has false return clone (no network); scrape; lock: has true; update initial_drops entry_or_insert; if running reconcile_running else active=[] queued=discovered; return clone.
  - `pub async fn start(self: &Arc<Self>) -> Result<CardFarmerState, EngineError>` — if !valid cookies Err(EngineError::Steam("Vui lòng cấu hình cookie sessionid và steamLoginSecure trong Cài đặt để quét huy hiệu Steam Community.")); if engine.active_account() none Err(EngineError::Steam("Vui lòng đăng nhập tài khoản Steam trước khi chạy Farm thẻ bài.")); discovered=scrape; cancel old task; lock: initial_drops = discovered map; has true; completed=[]; cards_dropped=0; if discovered empty → running false active/queued empty next_check None; apps_to_idle=[]; else running true started_at now next_check now+5m partition; apps_to_idle = active ids; engine.set_overlay_idling_apps("farmer", &apps_to_idle).await; if apps nonempty spawn loop; return get_state().
  - `pub async fn stop(&self) -> CardFarmerState` — cancel; merge active into queued dedupe by app_id keep first (active first? C# active.Select(merge).Concat(queued).GroupBy first → active entries first); clear active; running false next_check None; engine.set_overlay_idling_apps("farmer", &[]).await; return get_state().
  - `pub async fn shutdown(&self)`.
  - Loop: while not cancelled: lock next_check=now+5m; cancellable sleep 5m; prefs cookies valid else break; discovered=scrape; lock reconcile_running; keep_running=is_running; apps = active ids; engine.set_overlay_idling_apps("farmer",&apps).await; if !keep_running break; finally if not cancelled engine overlay [] and lock running=false next_check None.
  - Pure helpers public:
    - `pub fn has_valid_cookies(prefs: &AppPreferences) -> bool` (both session_id & login_secure non-blank).
    - `pub fn parse_badges_html(html: &str, known_name: impl Fn(i32)->String) -> Vec<FarmerQueuedGame>` — split `"badge_row "`, skip index0; regex `(?i)(\d+)\s+card\s+drops?\s+remaining` drops>0; regex `(?i)/gamecards/(\d+)` app_id>0; hours regex `(?i)([\d.,]+)\s*hrs\s+on\s+record` strip commas parse f64 round 1 (C# Math.Round(x,1) ties even → use round_ties_even? use `(h*10.0).round_ties_even()/10.0`); title = extract_badge_title(block) or known_name; map appId→game (later wins); return map values sorted playtime>=2.0 desc, drops asc, name lowercase asc (C# OrderByDescending playtime>=2 ThenBy drops ThenBy name).
    - `pub fn extract_badge_title(block: &str) -> String` — find `badge_title"`, `>`, `</div>`; inner; strip `<span...>.*?</span>` regex singleline case-insens; strip `<[^>]+>`; HTML decode (&nbsp; &amp; &quot; &lt; &gt; numeric); replace \u{00A0} with space; trim.
    - `pub fn partition_active_queued(all: &[FarmerQueuedGame], initial: &HashMap<i32,i32>) -> (Vec<FarmerActiveGame>, Vec<FarmerQueuedGame>)` — ready = playtime_hours>=2.0 sorted drops asc then playtime desc; if nonempty active_pick = ready.take(1) else active_pick = all sorted playtime desc take 24; active map with initial_drops = initial.get(app).unwrap_or(drops); queued = all excluding active ids (preserve all order? C# allRemaining.Where(!activeIds) input order sorted from scrape).
    - `pub fn reconcile_running_state(state: &mut CardFarmerState, initial_drops: &HashMap<i32,i32>, fresh: &[FarmerQueuedGame])` — port C# ReconcileRunningFarmerLocked: previous drops map from active+queued (try_add queued only if absent); fresh_by_id; for each prev: if fresh exists and drops < old add diff; if missing add old to cards_dropped and completed add if not exists; initial_drops try_add fresh; if fresh empty active/queued clear running false next None return; else partition; update state active/queued.
  - Scrape: cookie header `sessionid={trim}; steamLoginSecure={trim}; Steam_Language=english`; URLs page1 `https://steamcommunity.com/my/badges/?l=english`, page>1 `...&p={page}`; loop 1..=5; get_text_with_cookie timeout 15s; Err → break; html empty or contains "loginForm" case-insens → break; parse block; if !html.contains(&format!("p={}", page+1)) break; discovered map by app_id; return sorted.
  - Tests: fixtures HTML with badge rows (span title, drops, hrs, app id), loginForm/empty/no next page; title decode entities/nbsp; partition prefer one ≥2h vs batch up to 24; reconcile drops/completed; cookie validation; comparator sort; no network.
- CLI Task 4 handles farmer-status/scan/start/stop (no live start without consent; start errors if no cookies; close service).

---

### Task 4: CLI commands + README + offline E2E

**Files:**
- Modify: `rust/src/bin/usm_cli.rs`, `rust/README.md`
- Test: inline CLI parse tests; offline E2E manual.

**Interfaces:**
- Consumes: Task 1–3 services + existing engine/storage/http/artwork.
- Add `CliCommand` variants & parsers:
  - `DiscordStatus` (`discord-status`) — construct DiscordRpcService (needs `Arc<ArtworkResolver>` from `engine.artwork()`, http clone storage engine); wait short 500ms for initial reconcile? call `trigger_sync()`, sleep ~600ms (tokio) then get_status JSON, shutdown; no token. (No account needed? Engine constructed; service reads prefs; if disabled returns status disabled; no auto-resume needed.)
  - `UnlockerStatus` (`unlocker-status`) — construct TimedUnlocker(engine, storage); print get_state JSON; shutdown service? none running; no auto-resume? Status loads storage settings only.
  - `UnlockerConfig { min_sec: i32, max_sec: i32, idle: bool, skip_hidden: bool, queue: Vec<QueuedGameRef>? }` — CLI syntax: `unlocker-config --min <n> --max <n> [--no-idle] [--skip-hidden] <appId...>`; resolve names via engine.get_known_game_name? That requires library cache in memory; new process games_cache empty; names `App {id}` unless library loaded. Could pass optional `appId:name`? Keep `--queue <appId...>` and use `App {id}` or read storage load cache? Engine get_known_game_name only memory; could load cached games from Storage? Keep simple; names from `engine.get_known_game_name` -> App id; acceptable? Better allow `--queue "appId:Name"`? Plan says `--queue appId[,appId...]`; use names `App {id}`. Print state JSON.
  - `UnlockerStart { seconds: u64 }` (`unlocker-start [--seconds N]`, default 0) — auto_resume; new TimedUnlocker; start(); print initial state; sleep seconds if >0; stop().await; shutdown; print final state? Single JSON `{initial, final}` like idle-hold? Choose `{initial, final}`. Writes only if seconds>0 and queue; E2E won't run with seconds>0 (consent).
  - `UnlockerStop` (`unlocker-stop`) — new service (not running in new process); print stop state (running false) JSON; optional.
  - `FarmerStatus` (`farmer-status`) — new CardFarmer(engine, storage, http); print get_state JSON; shutdown.
  - `FarmerScan` (`farmer-scan`) — auto_resume? scan needs prefs cookies; if no cookies returns has false no network; with cookies would network to steamcommunity (blocked in env; timeout 15s maybe; cookies likely absent in E2E). Print state JSON; shutdown.
  - `FarmerStart` (`farmer-start`) — auto_resume; new CardFarmer; call start(); print state JSON; immediately stop/shutdown (single-shot; if cookies absent returns error exit 1 expected; no live start in E2E).
  - `FarmerStop` (`farmer-stop`) — print stopped state JSON.
  - Parse tests for all new commands/flags/errors.
- README append "Phase 4 commands" with examples + notes (Discord needs Discord Desktop running; Unix socket; unlocker/farmer require cookies/consent; no writes in E2E).
- Offline E2E (no QR needed, fresh temp data dir + file vault):
  - `discord-status` → JSON enabled false connected false message "Đang tắt" exit 0.
  - `unlocker-config --min 10 --max 20 --queue 730 2406770` → state intervals/queue; `unlocker-status` → persisted; `unlocker-start` → error (no active account) exit 1; `unlocker-stop` → state running false.
  - `farmer-status` → hasCommunityCookies false; `farmer-scan` → has false no network; `farmer-start` → error about cookies exit 1; `farmer-stop` → state.
  - Full `cargo test`, clippy, fmt.
  - Live Discord test only if Discord Desktop running on this machine (check `XDG_RUNTIME_DIR/discord-ipc-*`); report actual; don't require.
- Commit `feat(rust): add Discord RPC, timed unlocker and card farmer services with CLI` (trailer).

## Self-Review

- **Spec coverage (Phase 4):** Discord RPC Linux IPC/detectable/catalog/tiers/refresh/status (§5.6), Timed Unlocker queue/intervals/candidate/overlay/recent (§5.5/§5.6), Card Farmer cookies/scrape/partition/reconcile/overlay (§5.6), CLI/status/README. Còn lại: egui UI + Core actor + themes/fonts/ambient/i18n/global search + RAM measurement + polish = Plan 5.
- **Type consistency:** services consume existing engine public methods (`get_idling_status`, `get_known_game_name`, `get_sam_data`, `update_sam_achievements`, `set_overlay_idling_apps`, `active_account`, `artwork()`, `get_games_library`); models fields match `ApiContracts.cs`; CLI uses Arc services.
- **Test for Review Focus:** frames/IPC helpers (T1), unlocker selection/clamp/random/validation (T2), farmer scrape/partition/reconcile (T3), CLI parse/offline E2E (T4); concurrency/lock/cleanup inspected in reviews.
- **Proportion:** interfaces + tests + key rules; no full implementation bodies.

## Roadmap Plan 5

- **Plan 5 — egui UI + Core actor + polish:** `app.rs` Command/Event actor around engine/services; eframe app shell/frameless titlebar/sidebar/tray; theme tokens 18 presets + fonts + CPU ambient canvas; i18n vi-VN/en-US; all views (SignIn QR/creds/guard/local, Library/Favorites, Idling, SAM overlay, Timed Unlocker, Card Farmer, Auto-Idle, Free Games, Settings tabs), global search Ctrl+K, toasts/modals/tooltips; RAM measurement + README-vi + release packaging; parity audit.