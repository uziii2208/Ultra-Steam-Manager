# Rust Port — Phase 3: Steam Data Core (Library, SAM, Idling, Free Games, Artwork) — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Hoàn thiện phần dữ liệu headless của app: LocalSteam đầy đủ (ACF/stats/Web API/XML), SAM đọc/ghi thật qua raw `ClientGetUserStats`/`ClientStoreUserStats2` (+ fallback local/Web API), idling 32-slot rotation + heartbeat + kick session + free license, library merge (Unified Player.GetOwnedGames + PICS + local + Web API/XML), artwork 4-tier, free games radar + claim, và mở rộng `usm_cli` để chạy E2E thật (dùng refresh token đã lưu hoặc QR một lần).

**Architecture:** Thêm `steam/{sam.rs, idling.rs, library.rs}`, `services/{artwork.rs, free_games.rs}`, mở rộng `services/local_steam.rs`, `steam/engine.rs` (session accessors, SAM ops, idling controller, library cache, artwork/free-games wiring) và `src/bin/usm_cli.rs`. Đây là **Plan 3/5**.

**Tech Stack:** Rust 2021, reqwest 0.13, quick-xml 0.43, regex 1, steamkit-rs vendored (crate `steamkit`), steamkit-rs-protos (`steamkit_protos::steam::*`), tokio current_thread, serde_json, wiremock 0.6 (dev).

**Spec:** `docs/superpowers/specs/2026-12-21-rust-port-design.md`

## Global Constraints

- Chỉ thêm/sửa trong `rust/`; không sửa `backend/`/`src/` cũ.
- Không Electron/Tauri/WebKitGTK/browser, không HTTP server nội bộ.
- Secret/token không plaintext trên đĩa, không log/print; message lỗi tiếng Việt đúng như spec/C# (các chuỗi plan đã trích).
- Dùng rustup: `export PATH="$HOME/.cargo/bin:$PATH"`. Không override model subagent. Commit trailer:
  `Co-Authored-By: Claude Code <noreply@anthropic.com>`
- Mỗi task: TDD RED→GREEN, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` sạch; commit trên `feat/rust-port`.
- `UsmCli`/library không giữ token/log secret. Mọi lỗi mạng/timeout trả dữ liệu rỗng/None hoặc lỗi rõ ràng, không panic/treo.
- Steam CM: raw requests phải dùng `JobWaiter` (Task 8 Phase 1) và timeout (get 8s, store 10s, free-license 10s, unified 12s, PICS 12s); callback pump phải chạy; mọi temporary game session phải được khôi phục trong mọi nhánh (kể cả lỗi/hủy).
- Thêm dependency khi cần: `regex = "1"` (Task 5). `futures` nếu cần; tránh thêm dep nặng.
- Live test: môi trường hiện tại CM (`steamkit`) hoạt động, `api.steampowered.com` và CDN hoạt động, nhưng `store.steampowered.com`/`steamcommunity.com` bị chặn (HTTP 000) — E2E free-games/storesearch có thể rỗng, phải xử lý gracefully và ghi nhận thực tế; không che giấu lỗi mạng.

## Review Focus

1. **SAM correctness:** mask theo stat block (bỏ qua protected bits, bit 31, lock xóa bit), encode int round/float bits, CRC retry 1 lần khi `stats_out_of_date`/non-OK, local mode chỉ đọc (hoặc auto-upgrade khi có token CM cùng SteamID), error messages tiếng Việt; không ghi đè state cache khi store thất bại.
2. **Raw CM request safety:** GetUserStats/StoreUserStats2 correlation đúng job/game, timeout không treo, temporary `ClientGamesPlayed` luôn được restore khi lỗi/cancel, handler/waiter được cleanup, không panic khi response thiếu field.
3. **Idling invariants:** pool hiệu dụng distinct, tối đa 32 batch, pinned overlay ≤16, rotation 15 phút + wrap, timestamps, stop/teardown/logout clear & broadcast rỗng, heartbeat 45s, kick playing session khi bị block, custom status shortcut, không gửi packet khi chưa logged on.
4. **Library/artwork dữ liệu lạ:** JSON/XML hỏng, thiếu field, key rỗng, PICS thiếu `common`, cache file hỏng, file local thiếu, URL format thiếu `${FILENAME}`, batch rỗng; merge ưu tiên tên thật/playtime max; không panic, cache ghi an toàn.
5. **Free games/claim:** JSON search/store thiếu/hỏng, ticker parse appId, 15 phút TTL + đổi ngôn ngữ, fallback country US cho giveaway thiếu, claim local-mode auto-upgrade, message claim đúng C#, không log token.

---

### Task 1: LocalSteam data expansion (ACF, local stats, remote games, Web API SAM)

**Files:**
- Modify: `rust/src/services/local_steam.rs`
- Test: inline trong `local_steam.rs`

**Interfaces:**
- Consumes: `HttpClient`, `vdf::{parse_file, VdfNode}`, `steam::schema::{parse_schema_file, read_local_user_stats_file, ParsedSamSchema}`, `models::{GameItem, GameSamData, AchievementItem, StatItem}`.
- Produces (thêm vào `LocalSteam` / module):
  - `pub struct LocalSamRaw { pub schema: ParsedSamSchema, pub stat_values: std::collections::HashMap<u32, u32>, pub unlock_times: std::collections::HashMap<(u32, u8), i64> }`
  - `pub fn scan_installed_games(steam_path: &std::path::Path) -> Vec<GameItem>` — root `steamapps` + `libraryfolders.vdf` (`folderNode.get_string("path")` hoặc `folderNode.value` cho format cũ, normalize `\\`→`\`/`/`), đọc `appmanifest_*.acf` (`AppState` hoặc root: `appid`, `name` fallback `App {id}`, `LastPlayed`), bỏ qua 228980/250820, dedupe theo appId (last wins), sort name case-insensitive.
  - `pub fn load_local_sam_raw(steam_path: &std::path::Path, steam_id: &str, app_id: i32, language: &str) -> Option<LocalSamRaw>` — schema `appcache/stats/UserGameStatsSchema_{app_id}.bin` (parse_schema_file; lỗi/thiếu → None); `UserGameStats_{account_id32}_{app_id}.bin` (read_local_user_stats_file; lỗi/thiếu → map rỗng); `account_id32 = (steam_id.parse::<u64>().ok()? & 0xFFFF_FFFF) as u32`.
  - `pub fn enrich_games_with_local_achievement_counts(steam_path: &std::path::Path, steam_id: &str, games: &mut [GameItem])` — cho game có `achievements_total.is_none()` và có schema file: set `achievements_total = Some(len)`; nếu user bin tồn tại: đếm achievement có bit set trong `stat_values` hoặc unlock_time > 0 → `achievements_unlocked = Some(count)`.
  - `pub fn merge_games(remote: Vec<GameItem>, local: Vec<GameItem>) -> Vec<GameItem>` — merge theo app_id (bỏ 228980/250820), remote base; local: nếu name remote rỗng/`App ` → lấy local name; `last_played_unix = max`; giữ playtime remote; sort playtime desc rồi name case-insensitive (khớp C# LoadMergedLocalGames).
  - `pub fn parse_webapi_owned_games(json: &serde_json::Value) -> Vec<GameItem>` — `response.games[]`: `appid`, `name` fallback `App {id}`, `playtime_forever`, `rtime_last_played`; skip appid <= 0.
  - `pub fn parse_community_games_xml(xml: &str) -> Vec<GameItem>` — `<games><game><appID>..</appID><name>..</name><hoursOnRecord>` (dấu phẩy thập phân → bỏ, hours*60 round); lỗi parse → vec![].
  - `pub fn parse_community_games_html_json(html: &str) -> Vec<GameItem>` — tìm `data-profile-gameslist="..."`, HTML-unescape, parse JSON `rgGames[]` (appid/name/playtime_forever/rtime_last_played); lỗi → vec![].
  - `impl LocalSteam`:
    - `pub fn scan_installed_games(&self) -> Vec<GameItem>` (dùng steam_install_path)
    - `pub fn load_local_sam_raw_for(&self, steam_id: &str, app_id: i32, language: &str) -> Option<LocalSamRaw>`
    - `pub fn enrich_local_achievement_counts(&self, steam_id: &str, games: &mut [GameItem])`
    - `pub async fn fetch_remote_owned_games(&self, steam_id: &str, web_api_key: Option<&str>) -> Vec<GameItem>` — nếu key non-empty: GET `https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/?key={urlencoded}&steamid={steamid}&include_appinfo=1&include_played_free_games=1&format=json` timeout 10s → parse_webapi_owned_games; nếu rỗng → Community XML GET `https://steamcommunity.com/profiles/{steam_id}/games?tab=all&xml=1` timeout 10s → thử parse xml; nếu rỗng và body chứa `data-profile-gameslist` → parse HTML JSON. Lỗi/timeout → vec![].
    - `pub async fn fetch_web_api_sam(&self, steam_id: &str, app_id: i32, fallback_name: &str, language: &str, api_key: &str) -> Option<GameSamData>` — GET `GetSchemaForGame/v2?key=..&appid=..&l={vietnamese|english}` + `GetPlayerAchievements/v1?key=..&steamid=..&appid=..` + global percentages (`https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={app_id}`) timeout 10s; parse qua `parse_webapi_sam(schema_json,&player_json,&global_percents, app_id, fallback_name)`; source `"web_api"`.
    - `pub fn parse_webapi_sam(...)` pure helper (public in module) — port C# `TryLoadWebApiSamData`: achievements name/displayName/description/icon/icongray/hidden==1; player achievements map apiname→(achieved==1, unlocktime); bitIndex=idx%32, statId=idx/32; global percent round 2; stats name/displayName/defaultvalue, Kind "int", StatNum = 1..; gameName fallback.
- Tests inline:
  - temp Steam dir fixture: `steamapps/libraryfolders.vdf` (new format 2 folders), `appmanifest_730.acf`, `appmanifest_440.acf`, excluded 228980; assert scan count/names/exclusion/order.
  - temp stats dir: build minimal binary schema/stats fixture (reuse encoding helpers) for app 100; `load_local_sam_raw` returns schema/values; missing schema → None; `enrich_games_with_local_achievement_counts` sets total/unlocked.
  - merge test remote/local name/playtime/lastPlayed.
  - parse_webapi_owned_games fixture; parse_community_games_xml fixture (commas hours, HTML entity); parse HTML gameslist fixture (escaped JSON); parse_webapi_sam fixture (1 ach achieved/unlocked, 1 stat default); malformed inputs → empty/None no panic.
  - wiremock test for `fetch_web_api_sam` using a test-only base URL override? Không bắt buộc; pure parse đủ; nếu muốn test HTTP có thể thêm constructor/base URL test hook (để builder quyết định, miễn không làm rối API).

- [ ] Step 1: viết tests fail trước (RED), run `cargo test services::local_steam::`.
- [ ] Step 2: implement, chạy test + clippy + fmt (GREEN).
- [ ] Step 3: commit `feat(rust): expand LocalSteam with ACF, local stats, Web API and XML parsing` (trailer).

---

### Task 2: SAM module (handler, pure compose, global percentages, masks, stat encoding)

**Files:**
- Modify: `rust/src/steam/mod.rs` (`pub mod sam;`)
- Create: `rust/src/steam/sam.rs`
- Test: inline trong `sam.rs`

**Interfaces:**
- Consumes: `services::http::HttpClient`, `steam::schema::{ParsedSamSchema, StatKind, AchievementSchemaEntry}`, `steam::job_wait::JobWaiter`, `models::{GameSamData, AchievementItem, StatItem}`, `steamkit`, `steamkit_protos::steam::*`.
- Produces:
  - `pub struct CachedSamState { pub crc_stats: u32, pub schema: ParsedSamSchema, pub raw_stats: HashMap<u32, u32>, pub unlock_times: HashMap<(u32, u8), i64> }` (Clone, Debug).
  - `pub struct SamUserStatsHandler { get: JobWaiter<CMsgClientGetUserStatsResponse>, store: JobWaiter<CMsgClientStoreUserStatsResponse> }` — `pub fn new() -> Self`; `pub fn wait_get(&self, job_id: u64, game_id: Option<u64>) -> oneshot::Receiver<CMsgClientGetUserStatsResponse>`; `pub fn wait_store(&self, job_id: u64, game_id: Option<u64>) -> oneshot::Receiver<CMsgClientStoreUserStatsResponse>`; `pub fn cancel_get(&self, job_id: u64)`, `cancel_store`; implement `ClientMsgHandler` for `EMsg::ClientGetUserStatsResponse` and `EMsg::ClientStoreUserStatsResponse`: parse `ClientMsgProtobuf::<T>::from_packet(packet)`, lấy target job id (`msg.header().proto.jobid_target` hoặc `IClientMsg::target_job_id()`), gọi `waiter.complete(job_id, Some(body.game_id), body)`. Lỗi parse → bỏ qua (không disconnect).
  - `pub fn parse_global_percentages(json: &serde_json::Value) -> HashMap<String, f64>` — `achievementpercentages.achievements[]` name + percent (number hoặc string parse f64); percent không parse → bỏ qua.
  - `pub async fn fetch_global_percentages(http: &HttpClient, app_id: i32) -> HashMap<String, f64>` — GET `https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={app_id}` timeout 6s; lỗi → map rỗng.
  - `pub fn compose_sam_data_with_percents(app_id: i32, fallback_name: &str, source: &str, schema: &ParsedSamSchema, raw_stats: &HashMap<u32, u32>, unlock_times: &HashMap<(u32, u8), i64>, global_percents: &HashMap<String, f64>) -> GameSamData` — port C# ComposeSamDataAsync: achieved nếu bit set HOẶC unlock_time>0; unlock_time chỉ khi achieved; global_percent = round 2 nếu có; stats giá trị default hoặc decode raw (float round 4); game_name = fallback_name non-empty ? fallback_name : schema.game_name non-empty ? schema.game_name : format!("App {app_id}").
  - `pub async fn compose_sam_data(http: &HttpClient, app_id, fallback_name, source, schema, raw_stats, unlock_times, language) -> GameSamData` (language unused trừ tương lai; gọi fetch_global_percentages + pure compose).
  - `pub fn compute_modified_achievement_blocks(schema, raw_stats, unlock_times, unlock_ids: &HashSet<String>, lock_ids: &HashSet<String>) -> HashMap<u32, u32>` — group schema.achievements theo stat_id; seed currentMask từ raw_stats mặc định 0 + bit nếu unlock_times ts>0; newMask = current; skip def.protected_by_server; unlock set bit `1u32 << bit_index`; lock clear bit; chỉ trả block khi newMask != currentMask; stat_id cast u32.
  - `pub fn encode_stat_value(kind: StatKind, value: f64) -> u32` — Int: round (ties even như Rust f64::round? C# Math.Round dùng banker's rounding; dùng `value.round_ties_even()` rồi cast i32→u32 unchecked, clamp? giữ `(value.round_ties_even() as i32) as u32`); Float: `(value as f32).to_bits()`.
  - `pub fn decode_stat_value(kind: StatKind, raw: u32) -> f64` — Float: `f32::from_bits(raw) as f64`; Int: `(raw as i32) as f64`.
  - `pub fn update_sam_state_after_store(state: &mut CachedSamState, crc_stats: u32, stat_mutations: &HashMap<u32,u32>, modified_blocks: &HashMap<u32,u32>, now_unix_sec: i64)`? Không bắt buộc; engine có thể tự cập nhật. Tests phải cover mask/encode/compose/global parse/state update nếu thêm helper.
- Tests:
  - `compute_modified_achievement_blocks`: protected skipped; unlock bit 0 & 31; lock clears; unchanged block omitted; multiple stats.
  - encode/decode int & float roundtrip (float 1.25 bits; int 7.6 → 8; negative cast).
  - compose with fixture schema (from Phase 1 tests) + raw stats + unlock times + global percents: achieved flags, unlock_time only when achieved, percent round 2, stats default/decoded float round 4, fallback game name.
  - parse_global_percentages fixture (number + string percent, invalid entries ignored) + malformed → empty.
  - `SamUserStatsHandler` unit test nếu khả thi (ví dụ dùng `SteamClient::new()` + `add_handler` + `receive_test_packet_msg` với packet tự tạo) — nếu khó, kiểm tra register/complete qua JobWaiter đã test; ghi chú.

- [ ] Step 1: tests RED `cargo test steam::sam::`.
- [ ] Step 2: implement + `pub mod sam;`, GREEN + clippy/fmt.
- [ ] Step 3: commit `feat(rust): add SAM compose, masks, stat encoding and raw stats handler` (trailer).

---

### Task 3: Engine SAM operations + temp game session + free license claim

**Files:**
- Modify: `rust/src/steam/engine.rs` (session accessors, SAM cache, handler add, games played helper, SAM ops, claim)
- Modify: `rust/src/steam/sam.rs` nếu cần helper
- Test: inline trong `engine.rs`/`sam.rs`

**Interfaces:**
- Consumes: Task 2 `sam.rs`, Task 1 `LocalSteam` data methods, `Storage::root_dir()`, `SteamApps::{pics_get_product_info_for_ids, request_free_licenses}`, `SteamUnifiedMessages`, `SteamFriends`, `SteamUser`, protos `CMsgClientGamesPlayed`, `CMsgClientKickPlayingSession`, `CMsgClientGetUserStats`, `CMsgClientStoreUserStats2`, `CMsgClientGetUserStatsResponse`, `CMsgClientStoreUserStatsResponse`.
- Produces on `SteamEngine`:
  - Internal state additions (under existing locks / new `sam_gate: tokio::sync::Mutex<()>`): `sam_cache: Mutex<HashMap<(String, i32), CachedSamState>>`, `licensed_app_ids: Mutex<HashSet<i32>>`, `requested_free_license_apps: Mutex<HashSet<i32>>`, `games_cache: Mutex<HashMap<String, Vec<GameItem>>>`, `idling` (Task 4), `artwork: Arc<ArtworkResolver>` (Task 5/6 ordering: Task 6 changes constructor; for Task 3 keep existing constructor `SteamEngine::new(storage, local_steam)` and add artwork later in Task 6 — note `new` signature will change in Task 6 and Task 7 CLI updated).
  - Session: `logon_core` adds `SamUserStatsHandler` via `client.add_handler(SamUserStatsHandler::new())` before connect; stores `Arc<SamUserStatsHandler>` in `CmSession` (retrieve `client.get_handler::<SamUserStatsHandler>()`) + accessors `pub(crate) fn cm_client(&self) -> Option<Arc<SteamClient>>`, `cm_steam_apps`, `cm_steam_unified`, `cm_steam_friends`, `cm_steam_user`, `cm_licenses(&self) -> Vec<License>`? Keep minimal; engine methods can access `self.lock_state().session`.
  - `pub(crate) fn broadcast_games_played(&self, apps: &[i32], claim_session_if_blocked: bool)` — nếu chưa logged on return; build `ClientMsgProtobuf::<CMsgClientGamesPlayed>` with `client_os_type` (giá trị EOSType khớp C# Windows10 hoặc mặc định crate — builder chọn sau khi test; ưu tiên giữ hành vi C# nếu hoạt động; nếu không, dùng Linux), entries `game_id = GameID::from_app_id(app as i32).to_u64()` (kiểm tra parity `GameID` vendored; nếu shortcut custom status thì dùng GameID game type Shortcut/mod_id=u32::MAX via GameID setters or from_value; inspect `types/game_id.rs`), entry đầu `game_extra_info = active.custom_status`; apps rỗng + custom status → 1 shortcut entry; gửi qua client.send; lỗi bỏ qua. Nếu `claim_session_if_blocked && playing_blocked` → gửi `ClientMsgClientKickPlayingSession { only_stop_game: Some(false) }` trước và set playing_blocked false. Nếu apps nonempty → ensure free licenses cho batch (spawn async gọi `request_free_licenses`, cache granted/requested, thành công rebroadcast batch hiện tại — Task 4 sẽ cung cấp current batch; Task 3 dùng `apps` như hiện tại; thiết kế hàm nhận batch và rebroadcast chính batch đó).
  - `pub async fn get_sam_data(self: &Arc<Self>, app_id: i32) -> Result<GameSamData, EngineError>` — theo C# `GetSamDataAsync`: active account/none → Err NotLoggedIn? C# throws InvalidOperationException "Chưa đăng nhập tài khoản Steam." → dùng `EngineError::Steam("Chưa đăng nhập tài khoản Steam.".into())` hoặc NotLoggedIn (chọn một, test); prefs language; fallback name `get_known_game_name(app_id)` (Task 6 provides; tạm thời `App {app_id}` nếu chưa có library cache — thêm helper `pub fn known_game_name(&self, app_id) -> String` đọc games_cache hiện có); local mode: nếu có stored steamkit record cùng steam_id + token → thử `logon_with_refresh_token` (ignore lỗi); sau đó nếu steamkit & CM logged on → `try_fetch_cm_sam_data`; nếu ok update games cache counts + return; fallback local: `local_steam.load_local_sam_raw_for` + `compose_sam_data(..., source "local_schema")` + update counts; fallback Web API nếu key có → `local_steam.fetch_web_api_sam`; cuối cùng trả empty `GameSamData { app_id, game_name: fallback, achievements: [], stats: [], source: mode source }`.
  - `pub async fn update_sam_achievements(self: &Arc<Self>, app_id: i32, unlock_ids: &[String], lock_ids: &[String]) -> Result<GameSamData, EngineError>` — active else Err; local mode: auto-upgrade nếu có CM token else Err Steam("Chế độ 'Steam trên máy' chỉ cho phép xem thử. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để ghi thành tựu thật lên máy chủ Valve!"); nếu không logged on → Err Steam("Đang kết nối lại máy chủ Steam CM, vui lòng thử lại sau vài giây."); acquire `sam_gate`; `with_temp_game_session(app_id, || ...)`: ensure state (fetch nếu chưa cache); compute modified blocks (HashSet case-insensitive; so sánh id `eq_ignore_ascii_case`); nếu blocks nonempty gửi StoreUserStats2 (job id, game_id, settor/settee steam_id, crc_stats, explicit_reset Some(false), stats entries) chờ response 10s; nếu eresult != OK hoặc stats_out_of_date: refetch `try_fetch_cm_sam_data_internal` (cập nhật cache) rồi tính lại blocks & retry 1 lần; nếu vẫn non-OK → Err Steam(format!("Steam CM từ chối lưu thay đổi ({result:?}). Một số thành tựu có thể được bảo vệ phía máy chủ (Server-Side).")); nếu OK: update state.crc_stats = resp.crc_stats; update raw_stats masks + unlock_times (set bits thiếu/<=0 → now_sec; clear bits → remove key); refetch data (nếu được) else compose từ state; update games cache counts; return.
  - `pub async fn update_sam_stats(self: &Arc<Self>, app_id: i32, updates: &[(String, f64)]) -> Result<GameSamData, EngineError>` — tương tự: local error message "Chế độ 'Steam trên máy' chỉ cho phép xem thử. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để lưu chỉ số thống kê thật lên máy chủ Valve!"; ensure state; với mỗi update tìm stat schema `eq_ignore_ascii_case`; skip protected/không tìm thấy; encode theo kind; gửi StoreUserStats2; non-OK → Err Steam(format!("Steam CM từ chối lưu chỉ số ({result:?}).")); update state.raw_stats; refetch/compose.
  - `pub async fn reset_sam(self: &Arc<Self>, app_id: i32, reset_stats: bool) -> Result<GameSamData, EngineError>` — get current; lock_ids = achievements achieved && !protected; nếu nonempty update_sam_achievements([], lock_ids); nếu reset_stats && stats nonempty: zero mutations cho stats !protected && !increment_only → update_sam_stats; return updated.
  - `pub async fn claim_free_license(self: &Arc<Self>, app_id: i32, parent_app_id: Option<i32>) -> Result<(bool, String), EngineError>` — port C# exact cases/messages (đã liệt kê ở spec/Task 3 Phase 2 brief):
    - app_id <=0 → Ok((false, "AppID không hợp lệ.".into()))
    - active none → Ok((false, "Vui lòng đăng nhập tài khoản Steam trước khi nhận game miễn phí.".into()))
    - local mode + stored CM token cùng steam_id → thử logon (ignore error? C# await, lỗi sẽ throw? bọc thử, nếu lỗi tiếp tục dùng trạng thái hiện tại); nếu !CM logged on → Ok((false, "Cần đăng nhập qua Quét mã QR hoặc Tài khoản Steam để nhận trực tiếp giấy phép vào tài khoản.".into()))
    - to_request = parent nếu >0 && != app_id, rồi app_id; `steam_apps.request_free_licenses(&to_request)` timeout 10s; timeout → Ok((false, "Quá thời gian chờ phản hồi từ máy chủ Steam CM.".into())); cb.result()==OK: mark licensed granted_apps; nếu granted chứa app_id hoặc granted_packages non-empty → clear games_cache[steam_id]; Ok((true, "Đã kích hoạt giấy phép miễn phí trực tiếp vào tài khoản Steam của bạn!".into())); nếu licensed chứa app_id → Ok((true, "Trò chơi / Gói nội dung này đã có sẵn trong tài khoản Steam của bạn.".into())); còn lại → Ok((false, "Gói khuyến mãi 100% này yêu cầu xác nhận giỏ hàng 0₫ trên Steam Store — đang mở trang nhận game...".into())); lỗi other → Ok((false, err.to_string())).
  - Temp session helper: `async fn with_temp_game_session<T>(&self, app_id: i32, fut: impl Future<Output=T>) -> T` — trước khi chạy: nếu CM logged on, lấy batch hiện tại (Task 4; Task 3 dùng singleton [app_id] hoặc pool rỗng → broadcast [app_id] claim blocked); nếu batch không chứa app_id: broadcast [app_id] + batch cũ tối đa 31 apps, claim_session_if_blocked=true, chờ 220ms; chạy fut; finally khôi phục broadcast batch hiện tại (rỗng nếu không idling) — đảm bảo khôi phục kể cả lỗi/cancel.
  - `try_fetch_cm_sam_data` internal: schema cache file `root/cache/schemas/UserGameStatsSchema_{app_id}.bin` (create dir, write best-effort); fallback old cached schema/local steam schema file; raw stats/unlock times parse từ response; cache state; compose.
- Tests: pure logic tests from T2; engine-level tests cho validation/error messages (no active → NotLoggedIn/expected message; local mode update error without token; reset logic pure?); live E2E qua CLI ở Task 7 (read SAM, optionally write with user consent). Handler add compile.

- [ ] Step 1: tests RED cho validation/error paths có thể test offline.
- [ ] Step 2: implement; kiểm tra handler API vendored (`add_handler`, `get_handler`, `ClientMsgProtobuf` header fields, `GameID` setters, `EResult` variants).
- [ ] Step 3: full tests/clippy/fmt GREEN; commit `feat(rust): add SAM engine operations, temp game session and free license claim` (trailer).

---

### Task 4: Idling engine (controller + heartbeat + broadcast integration)

**Files:**
- Modify: `rust/src/steam/mod.rs` (`pub mod idling;`)
- Create: `rust/src/steam/idling.rs`
- Modify: `rust/src/steam/engine.rs`
- Test: inline trong `idling.rs` + `engine.rs`

**Interfaces:**
- Consumes: `models::{IdlingStatus, QueuedGameRef}`, `Storage::{get/set auto_idle config}`, `CMsgClientGamesPlayed`, existing `broadcast_games_played`.
- Produces `steam/idling.rs`:
  - `pub const MAX_STEAM_CONCURRENT_SLOTS: usize = 32; pub const BATCH_ROTATION_MS: u64 = 15 * 60 * 1000; pub const IDLING_HEARTBEAT_SECS: u64 = 45;`
  - `#[derive(Debug, Default)] pub struct IdlingController`:
    - `pub fn new() -> Self`
    - `pub fn toggle_manual(&mut self, app_id: i32, now_ms: u64) -> bool` (returns added; app_id<=0 ignore)
    - `pub fn set_manual(&mut self, app_ids: &[i32], now_ms: u64)` (filter >0 distinct, reset batch index 0, next rotation set nếu len>32)
    - `pub fn stop_all(&mut self)`
    - `pub fn set_overlay(&mut self, source: &str, app_ids: &[i32], now_ms: u64)` (`"unlocker"` / `"farmer"`; filter >0 distinct take 32)
    - `pub fn rotate_now(&mut self, now_ms: u64)`
    - `pub fn tick(&mut self, now_ms: u64) -> Vec<i32>` — nếu batch_total>1: nếu next_rotation==0 set now+15m; nếu now>=next → index=(index+1)%total, next=now+15m; trả current batch.
    - `pub fn effective_pool(&self) -> Vec<i32>` (unlocker + farmer + manual distinct)
    - `pub fn current_batch(&self) -> (Vec<i32>, usize /*batch_idx 0-based*/, usize /*total*/)` — nếu pool<=32 → (pool,0,1); pinned = unlocker+farmer distinct take 16; pinned_set; rotatable = pool-pinned; slots_per_batch=max(1,32-pinned.len()); total=max(1,ceil(rotatable.len/slots_per_batch)); safe_idx=index%total; slice rotatable[safe_idx*slots .. +slots]; batch = pinned + slice, take 32.
    - `pub fn started_at(&self) -> HashMap<i32, i64>` (ms)
    - `pub fn status(&self, is_cm_connected: bool, auto_idle_app_ids: Vec<i32>, auto_idle_enabled: bool) -> IdlingStatus` (active ids, current batch, batch_index 1-based, batch_count, next_rotation_at_unix_ms only if total>1 && next>0, started map, auto fields)
    - sync timestamps helper: remove ids not in pool; add now for new ids; set/clear rotation based on count>32.
    - `pub fn is_empty(&self) -> bool`
  - Tests: union/distinct; <=32 single batch; 40 manual → pinned none, slots 32, total 2, batch1 32/batch2 8; overlay 20 pinned (16) + manual 40 rotatable 40 slots16 total3; batch slice + wrap; tick/time rotation; timestamps add/remove; rotate_now; custom overlay isolate; stop_all clears.
- Engine integration:
  - Add field `idling: std::sync::Mutex<IdlingController>`.
  - `pub fn get_idling_status(&self) -> IdlingStatus` (auto idle config from storage).
  - `pub async fn toggle_idling_app(self: &Arc<Self>, app_id: i32) -> Result<IdlingStatus, EngineError>` — app_id<=0 return status; `ensure_idling_capable().await?`; lock idling toggle; broadcast current batch with claim if added; return status.
  - `pub async fn set_idling_apps(self: &Arc<Self>, app_ids: &[i32]) -> Result<IdlingStatus, EngineError>` — ensure capable if nonempty; lock set_manual; broadcast current batch claim if any; status.
  - `pub async fn stop_all_idling(self: &Arc<Self>) -> Result<IdlingStatus, EngineError>` — lock stop_all; broadcast empty (claim false); status.
  - `pub async fn rotate_idling_batch_now(self: &Arc<Self>) -> Result<IdlingStatus, EngineError>` — lock rotate_now; broadcast batch claim if pool nonempty; status.
  - `pub async fn set_overlay_idling_apps(self: &Arc<Self>, source: &str, app_ids: &[i32]) -> IdlingStatus` — (no error) lock set_overlay; broadcast claim if overlay nonempty; status.
  - `pub fn set_auto_idle_list(&self, app_ids: &[i32], enabled: bool) -> Result<IdlingStatus, EngineError>` — storage.set_auto_idle_config; status.
  - `pub(crate) async fn ensure_idling_capable(self: &Arc<Self>) -> Result<(), EngineError>` — active account else Err Steam("Chưa đăng nhập tài khoản Steam."); if mode local: check saved steamkit record same steam_id + token → logon_with_refresh_token (propagate error? C# .GetAwaiter().GetResult() throws; map to EngineError) else Err Steam("Chế độ 'Steam trên máy' chỉ dùng để xem thư viện/SAM cục bộ. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để treo giờ chơi thật trên máy chủ Valve!"); if !logged on && last creds exist → schedule reconnect (existing) — otherwise proceed? C# schedules; ensure returns Ok if active non-local even if reconnecting; broadcast no-ops if not logged on.
  - Heartbeat: in existing session anti-away loop (now 45s) also tick idling: if logged on: lock idling, `let batch = idling.tick(now_ms)`; if effective pool nonempty && !playing_blocked → broadcast batch; anti-away persona reassert; careful locks: don't hold idling while calling broadcast (which locks state/client clone; copy batch first).
  - On logon commit (initialize_and_auto_resume path): after switch/logon success, if auto_idle_enabled && !auto_ids.empty → set manual idling apps auto_ids + broadcast (in `initialize_and_auto_resume` after successful resume; also maybe on fresh logon? C# only auto-resume; keep same).
  - On switch/logout/select_local/shutdown: clear all idling (stop_all) and broadcast empty if logged on before teardown (C# ClearAllIdlingInternal broadcasts []). Also clear overlay? unlocker/farmer Plan 4; clear all for now.
  - `broadcast_games_played` uses current batch if not passed; Task 3 helper should support explicit apps; integrate.
  - Tests: controller tests; engine offline tests for ensure_idling_capable errors / auto-idle storage / local-mode error message; broadcast no-op when not logged on.

- [ ] Step 1: tests RED cho controller + engine validation.
- [ ] Step 2: implement controller + engine integration; refactor Task 3 broadcast helper to share current batch; ensure no deadlocks (don't hold idling mutex over awaits/locks).
- [ ] Step 3: GREEN + commit `feat(rust): add idling controller with 32-slot rotation and heartbeat` (trailer).

---

### Task 5: Artwork resolver (4-tier)

**Files:**
- Modify: `rust/Cargo.toml` (thêm `regex = "1"`)
- Modify: `rust/src/services/mod.rs` (`pub mod artwork;`)
- Create: `rust/src/services/artwork.rs`
- Test: inline trong `artwork.rs`

**Interfaces:**
- Consumes: `HttpClient`, `LocalSteam` (steam_install_path), `models::GameItem`, `steamkit::types::key_value::KeyValue` (PICS common), serde.
- Produces:
  - `#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)] #[serde(rename_all="camelCase", default)] pub struct CachedArtworkEntry { pub cover_url: Option<String>, pub header_url: Option<String>, pub hero_url: Option<String>, pub parent_app_id: i32, pub checked_at_unix_sec: i64 }`
  - `pub enum ArtResolved { LocalFile(PathBuf), Url(String) }`
  - `pub struct ArtworkResolver { http: HttpClient, local_steam: Arc<LocalSteam>, cache_file: PathBuf, cache: Mutex<HashMap<i32, CachedArtworkEntry>>, local_paths: Mutex<HashMap<i32, LocalArtworkPaths>> }` (LocalArtworkPaths private struct cover/header/hero PathBuf + checked Instant).
  - `pub fn new(http: HttpClient, local_steam: Arc<LocalSteam>, cache_file: PathBuf) -> Self` — load cache file JSON map best-effort (corrupt → empty).
  - `pub fn try_get_cached(&self, app_id: i32) -> Option<CachedArtworkEntry>`
  - `pub fn ingest_pics_common(&self, app_id: i32, common: &KeyValue)` — cover = library_assets_full.library_capsule.image/image2x localized (english, vietnamese, first non-empty) hoặc library_assets.library_capsule OR small_capsule localized; header = library_assets_full.library_header... / library_assets.header_image / header_image; hero = library_assets_full.library_hero / library_assets.library_hero; parent = common["parent"] int; normalize relative URL `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app_id}/{rel.trim_start_matches('/')}`; update entry, checked_at now if cover/header.
  - `pub async fn enrich_games(&self, games: &mut [GameItem])` — port C#: for each missing/not recently checked (checked <6h && no urls) batched StoreBrowse `GetItems/v1` chunks 85 (US/english include_assets), then fallback per unresolved via local librarycache URLs or CDN HEAD probes (`steam/apps/{id}/library_600x900.jpg`, `header.jpg`, `capsule_616x353.jpg`, `library_hero.jpg`, timeout 3.5s); then parent app inheritance and test-server base-title sibling inheritance (regex `(?i)(\s*[-–:]\s*(Public Test|Test Server|Experimental Server|Beta Test|Playtest|PTS|Staging|Technical Test|Test))+$` strip; normalize base title alnum lowercase; optional store search `https://store.steampowered.com/api/storesearch/?term={escaped}&l=english&cc=US` timeout 5s for up to 12 unresolved; on failure keep); stamp g.cover_url = cover.or(header), g.header_url = header.or(cover), g.hero_url = hero.or(header).or(cover); save cache if dirty (atomic tmp+rename, ignore errors).
  - `pub async fn resolve(&self, app_id: i32, kind: &str) -> Option<ArtResolved>` — local librarycache path first (`appcache/librarycache/{app_id}/**` filenames priority: cover `library_600x900.jpg`,`library_capsule.jpg`,`library_capsule_2x.jpg`,`header.jpg`; header `header.jpg`,`library_header.jpg`,`library_600x900.jpg`,`library_capsule.jpg`; hero `library_hero.jpg`,`library_hero_2x.jpg`,`header.jpg`,`library_600x900.jpg`; legacy flat `{appId}_library_600x900.jpg`, `{appId}_header.jpg`, `{appId}_library_hero.jpg`); then cache/storebrowse/probe URL like C# `ResolveArtEndpointAsync` (kind header/banner uses header or cover; hero hero/header/cover; default cover/header).
  - Pure helpers public cho test: `pub fn strip_test_server_suffix(name: &str) -> Option<String>` (trả stripped nếu khác name non-empty); `pub fn normalize_base_title(title: &str) -> String`; `pub fn build_store_asset_url(format: &str, relative: &str) -> String` (nếu http(s) giữ nguyên; nếu format chứa `${FILENAME}` thay; nếu không → `steam/apps/{rel}`; prefix base); `pub fn parse_store_browse_items(json: &Value) -> Vec<(i32, CachedArtworkEntry)>` (assets fields: library_capsule/2x, header, main_capsule, small_capsule, library_hero/2x; choose cover=library_capsule||2x||main||header; header=header||main||small||libcap; hero=hero||2x||main||header; fmt default `steam/apps/{appId}/${FILENAME}`); `pub fn local_artwork_paths(lib_cache_dir: &Path, app_id: i32) -> LocalArtworkPaths` with tests temp dir both layouts.
  - `pub fn save_cache(&self)` / internal.
- Tests: strip_test_server_suffix cases ("Paladins - Public Test", "Game: Test Server", "Normal"); normalize base; build_store_asset_url; parse_store_browse_items fixture nested assets + missing assets ignored; local artwork paths temp dir modern + flat; malformed cache file load empty; empty games enrich no-op; resolve local file returns LocalFile.

- [ ] Step 1: tests RED.
- [ ] Step 2: implement + add regex dep; GREEN + clippy/fmt.
- [ ] Step 3: commit `feat(rust): add 4-tier artwork resolver` (trailer).

---

### Task 6: Library merge engine (Unified Player + PICS + local + cache + artwork)

**Files:**
- Modify: `rust/src/steam/mod.rs` (`pub mod library;`), `rust/src/steam/library.rs` (new), `rust/src/steam/engine.rs`
- Test: inline trong `library.rs`/`engine.rs`

**Interfaces:**
- Consumes: Task 1 `LocalSteam`, Task 2/3 `sam`/engine caches, Task 5 `ArtworkResolver`, `SteamUnifiedMessages`, `SteamApps`, `models::GameItem`, `Storage::{load_cached_games, save_cached_games}`, `steamkit_protos::steam::{CPlayer_GetOwnedGames_Request, CPlayer_GetOwnedGames_Response}`.
- Produces:
  - `SteamEngine` giữ nguyên constructor `new(storage: Arc<Storage>, local_steam: Arc<LocalSteam>) -> Arc<Self>`; bên trong tự tạo `artwork: Arc<ArtworkResolver>` với `HttpClient::new()`, `Arc::clone(&local_steam)`, `storage.root_dir().join("cache/artwork_v3.json")`; thêm `pub fn artwork(&self) -> Arc<ArtworkResolver>` accessor (CLI/Task 7 dùng cho lệnh `art`, hoặc tự tạo resolver tương đương). Không phá vỡ các test/call site hiện có.
  - `steam/library.rs` helpers:
    - `pub fn map_owned_games_response(resp: &CPlayer_GetOwnedGames_Response) -> Vec<GameItem>` — skip appid <=0 / 228980 / 250820; name blank → `App {id}`, playtime_forever, rtime_last_played.
    - `pub fn parse_pics_package_appids(kv: &KeyValue) -> Vec<u32>` — key_values["appids"].children values as u64 >0.
    - `pub fn parse_pics_app_product(app_id: u32, kv: &KeyValue) -> Option<(GameItem, KeyValue /* common clone/ref? */)>` — common node type == "game" case-insensitive; name nonempty; return GameItem + reference/common for artwork ingest. (Use `KeyValue` API; implementer inspect `types/key_value.rs`; nếu KeyValue không Clone, tách helper nhận `&KeyValue common` + trả (Option<GameItem>, bool).)
    - `pub fn sort_games(games: &mut [GameItem])` — playtime desc then name lowercase asc.
  - `SteamEngine` fields: `games_cache: Mutex<HashMap<String, Vec<GameItem>>>` (exists from T3), `licenses: Vec<License>` in EngineState (Phase 2 already stores license list — verify field; if absent add).
  - Methods:
    - `pub fn get_known_game_name(&self, app_id: i32) -> String` — active account games_cache entry name non-empty else format!("App {app_id}") (C# GetKnownGameName).
    - `pub async fn get_games_library(self: &Arc<Self>, refresh: bool) -> Result<Vec<GameItem>, EngineError>` — port C# GetGamesLibraryAsync:
      - no active → Ok(vec![])
      - !refresh: games_cache[steam_id] nonempty → return; storage.load_cached_games(steam_id): nếu Some nonempty: check missing art (cover/header blank) | missing playtime (is_cm_logged_on && all playtime==0); nếu missing_playtime && steamkit: try unified owned games merge max playtime/lastPlayed/name fallback; nếu missing_art || missing_playtime: artwork.enrich_games; storage.save_cached_games; games_cache insert; return diskCached; nếu không có cache → proceed refresh.
      - refresh: prefs; merged HashMap<i32, GameItem>:
        0. if steamkit mode && is_cm_logged_on: unified service `unified.create_service("Player")`, `send_message::<CPlayer_GetOwnedGames_Request, CPlayer_GetOwnedGames_Response>("Player.GetOwnedGames#1", req)` req `steamid: Some(steam_id_u64)`, `include_appinfo: Some(true)`, `include_played_free_games: Some(true)`, `include_free_sub: Some(false)`; timeout 12s; result result()==EResult::OK; body() games map; add; mark licensed_app_ids.
        1. remote = local_steam.fetch_remote_owned_games(steam_id, prefs.steam_web_api_key.as_deref()) merge max playtime/lastPlayed (name if missing).
        2. local = local_steam.scan_installed_games() merge (max lastPlayed, name fallback if App prefix).
        3. if steamkit mode && is_cm_logged_on: wait up to 2.5s for licenses if empty (100ms polls); active licenses = package_id != 0 && license_flags_value / expired check (inspect License accessors); chunks 150 packages: `pics_get_product_info_for_ids(&[], &pkg_reqs, false)` (PICSRequest::new(pkg, access_token)) timeout 12s; for each result in ResultSet.Results? inspect `types/job_id.rs` ResultSet API; collect appids from each package key_values; mark licensed; unknown apps not in alreadyKnown; chunks 140 apps: request PICS product info (&app_reqs, &[], false) timeout 12s; for each app kv common: artwork.ingest_pics_common(app_id, common); type game case-insensitive; name nonempty; add GameItem playtime 0; (limit 2500 owned app ids like C# Take(2500)).
        4. local enrich achievement counts for merged values.
      - sort; artwork.enrich_games; games_cache + storage.save_cached_games; return.
    - `pub(crate) fn update_cached_game_achievement_counts(&self, steam_id: &str, app_id: i32, sam: &GameSamData)` — update games_cache entry total/unlocked.
    - SAM methods in T3 use `get_known_game_name` (previous placeholder can be replaced).
- Tests: map_owned_games_response fixture proto; parse_pics_package_appids with KeyValue fixture (if constructible; inspect crate; else helper over BinaryKv? keep KeyValue test if possible); parse_pics_app_product; sort_games; engine get_known_game_name/empty library when no active; cached games load path perhaps with temp storage and fake cache file (no CM) returning cached games enriched? Artwork enrich network on cached might call network; use cached entries with cover/header set and fresh checked_at to avoid HTTP; test refresh/cache behavior offline maybe partial. Live E2E in Task 7.

- [ ] Step 1: tests RED.
- [ ] Step 2: implement; inspect vendored `KeyValue`, `AsyncJob`/`ResultSet` APIs, `License` accessors, proto field names (`CPlayer_GetOwnedGames_Request` fields likely `steamid: Option<u64>`, `include_appinfo: Option<bool>`, etc.).
- [ ] Step 3: GREEN + update all SteamEngine::new call sites (cli, tests); commit `feat(rust): add library merge via unified player, PICS, local and cache` (trailer).

---

### Task 7: Free games service + CLI extensions + live E2E

**Files:**
- Modify: `rust/src/services/mod.rs` (`pub mod free_games;`), create `rust/src/services/free_games.rs`
- Modify: `rust/src/bin/usm_cli.rs`
- Modify: `rust/README.md`
- Test: inline `free_games.rs` + `usm_cli.rs`; live E2E manual.

**Interfaces:**
- Consumes: `HttpClient`, `models::{FreeSteamEventsCatalog, FreeSteamDealItem}`, regex crate, `SteamEngine` (T1–T6 methods + `claim_free_license`), `ArtworkResolver::resolve`.
- Produces `services/free_games.rs`:
  - `pub struct FreeGamesService { http: HttpClient, cache: Mutex<Option<(String, std::time::Instant, FreeSteamEventsCatalog)>> }`
  - `pub fn new(http: HttpClient) -> Self`
  - `pub fn cached_giveaway_count(&self) -> usize`
  - `pub async fn get_free_events(&self, language: &str, force_refresh: bool) -> FreeSteamEventsCatalog` — steam_lang english if en-US else vietnamese; cache hit nếu !force && lang same && elapsed<15m; fetch 3 search URLs (VN specials `https://store.steampowered.com/search/results/?maxprice=free&specials=1&ndl=1&cc=VN&l={steam_lang}&json=1`, US specials `cc=US&l=english`, trending `maxprice=free&filter=popularnew&category1=998&ndl=1&cc=VN&l={steam_lang}&json=1`) song song (tokio::join! or spawn); extract ids: `items[].logo` regex `/steam/apps/(\d+)/`; giveaway_ids = distinct VN+US; trending_ids = trending exclude giveaway set distinct take 12; metadata via StoreBrowse `https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={escaped}` input JSON `{"ids":[{"appid":N},...],"context":{"country_code":"VN","language":"{steam_lang}"},"data_request":{"include_assets":true,"include_basic_info":true,"include_release":true}}` timeout 12s; missing giveaways retry with country_code US; map to `FreeSteamDealItem` per C# fields (kind giveaway/free_popular; itemTypeLabel type==4 "DLC / Gói mở rộng" else "Game"; shortDescription basic_info.short_description default ""; publisher first publishers[0].name else developers[0].name else ""; originalPriceFormatted formatted_original_price optional; finalPriceFormatted formatted_final_price default "Miễn phí" (vietnamese) / "Free"; discountPct default 0, giveaways if <=0 set 100; freeToKeepEndsUnix free_to_keep_ends >0; headerUrl/coverUrl assets; storeUrl `https://store.steampowered.com/app/{id}`); catalog fetched_at_unix_ms now; cache replace; return.
  - Pure helpers public tests: `pub fn extract_app_ids_from_search(json: &Value) -> Vec<i32>`; `pub fn parse_store_items(json: &Value, steam_lang: &str) -> HashMap<i32, FreeSteamDealItem>`; `pub fn build_asset_url(format: &str, rel: &str) -> String`; `pub fn steam_language(language: &str) -> &'static str`.
  - Tests: search fixture (logo URLs, invalid) ; store items fixture (giveaway DLC parentAppId/prices/assets/basic_info/publishers, free_popular, missing assets/bpo); empty/malformed → empty; TTL/language cache logic with a test hook? HTTP calls hardcoded URLs make cache test hard; test pure parse + maybe expose constructor with base URLs? Keep pure + live E2E; can test cache behavior by test-only method? not required.
- CLI extensions in `usm_cli.rs`:
  - `CliCommand` thêm: `Library { refresh: bool }`, `Sam { app_id: i32 }`, `SamUnlock { app_id: i32, achievement_ids: Vec<String> }`, `SamLock { app_id, achievement_ids }`, `SamStat { app_id, stat_id: String, value: f64 }`, `Idle { app_ids: Vec<i32> }`, `IdleHold { seconds: u64, app_ids: Vec<i32> }`, `IdleStatus`, `IdleStop`, `FreeGames { refresh: bool }`, `Claim { app_id: i32, parent_app_id: Option<i32> }`, `Art { app_id: i32, kind: String }`.
  - Parse rules: `--refresh` flag for library/free-games; sam ids integers; sam-stat value f64; claim `--parent <id>` optional; art kind default "cover" (cover/header/hero); idle accepts 1+ app ids; idle-hold `<seconds> <appId...>`; tests updated for all.
  - Setup changes: `SteamEngine::new(storage, local_steam)` giữ nguyên (engine tự tạo artwork resolver dùng cùng cache path); `FreeGamesService::new(http.clone())`; lệnh `art` dùng `engine.artwork()` (sau khi tạo engine) hoặc resolver riêng cùng cache path.
  - Command handlers: library/sam/sam-unlock/sam-lock/sam-stat/idle/idle-hold/idle-status/idle-stop/claim call `initialize_and_auto_resume()` first (resume saved active account; if error print status error & exit 1; for `library` if no active account maybe still returns [] or attempt local? auto-resume local active handles). Print pretty JSON results. `idle-hold`: set idling apps, print initial status, sleep `seconds` while engine heartbeat runs (tokio sleep; for short holds no extra broadcast beyond set; acceptable), print final status, stop_all_idling, shutdown. `art` does not need engine/session; construct ArtworkResolver resolve and print `{localFile}` or `{url}` JSON.
  - README append Phase 3 CLI commands + E2E steps.
- Live E2E (human QR scan needed once; use fresh `/tmp/usm-e2e-p3`, `USM_VAULT_BACKEND=file`):
  1. `usm_cli login qr` (controller will print QR for user) → account saved.
  2. `usm_cli status` → isCmLoggedOn true.
  3. `usm_cli library --refresh` → JSON array; verify non-empty and includes owned app(s) (e.g. 1794830) with names/playtime; note if remote XML blocked but unified/PICS worked.
  4. `usm_cli sam <owned app with schema, e.g. 1794830 or 730>` → achievements/stats list (read-only; source steamkit_cm).
  5. `usm_cli idle-hold 8 <owned app id>` → idling status shows activeAppIds/currentBatchAppIds containing app; broadcast sent; after hold stop; no error. (Cannot easily verify Steam-side In-Game externally, but packet send path is live; report honestly.)
  6. `usm_cli free-games` → catalog JSON; if `store.steampowered.com` blocked (HTTP 000) returns empty lists gracefully; report actual.
  7. `usm_cli art 730 cover` → local file path or URL (local librarycache likely exists; verify).
  8. `claim` live only if user consents or test with already-owned app: `usm_cli claim 1794830` → returns message (likely already owned/granted/requires cart); do not claim random giveaways without consent; report outcome.
  9. Inspect sessions.json token still enc:v1, secrets.key 600; cleanup temp dir.
- Note: SAM write E2E (`sam-unlock`/`sam-lock`/`sam-stat`) modifies real Steam account; implementer must NOT run live write without explicit user consent; covered by unit tests + code review; document commands for user. If user/controller later wants, test on a chosen app and restore.

- [ ] Step 1: tests RED (free_games pure + cli parse).
- [ ] Step 2: implement free_games + CLI; full tests/clippy/fmt.
- [ ] Step 3: live E2E as above (except write-SAM/claim not run live without consent; note pending human QR for controller).
- [ ] Step 4: update README; commit `feat(rust): add free games service and extend usm_cli for Phase 3 E2E` (trailer).

---

## Self-Review

- **Spec coverage (Phase 3):** LocalSteam Linux VDF/ACF/stats/community XML/Web API (§5.6); SAM read/write raw messages, schema cache, local/WebAPI fallback, protected bits, CRC retry (§5.5); idling pool/rotation/heartbeat/kick/free licenses/custom status (§5.5); library merge Unified/PICS/WebAPI/XML/local/cache (§5.5); artwork 4-tier (§5.6); free games + claim (§5.6); CLI E2E. Còn lại: Discord RPC, automation unlocker/card farmer, egui UI, polish/RAM (Plan 4–5).
- **Type consistency:** `LocalSamRaw`, `CachedSamState`, `SamUserStatsHandler`, `IdlingController`, `CachedArtworkEntry`, `ArtResolved`, `FreeGamesService`, `ArtworkResolver` signatures được nêu rõ; `SteamEngine::new` đổi chữ ký ở Task 6 và call sites updated; SAM ops dùng `GameSamData`/models hiện có.
- **Test for Review Focus:** (1) T2/T3 mask/encode/compose/CRC tests + validation; (2) T2 handler/T3 engine timeouts/cancel + temp session restore tests (pure/validation as feasible, live E2E); (3) T4 controller invariants tests; (4) T1/T5/T6 parse/cache/merge tests; (5) T7 free_games parse + claim messages tests.
- **Proportion:** interfaces + test assertions + rules; không chép full implementation.

## Roadmap các plan tiếp theo

- **Plan 4 — Background services headless:** Discord RPC (Unix socket, detectable catalog, 3-tier activity), Timed Achievement Unlocker, Card Farmer (badge scrape cookies), CLI commands (`unlocker-*`, `farmer-*`, `discord-*`) + tests/live.
- **Plan 5 — egui UI + polish:** Core actor Command/Event, egui app shell/themes/fonts/ambient canvas/tray, tất cả views & i18n, global search, settings; parity audit, đo RSS, README-vi, packaging notes.