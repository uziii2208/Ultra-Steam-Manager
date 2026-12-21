# Rust Port — Phase 2: Steam Session & Headless CLI — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Xây lớp HTTP client + LocalSteam (Linux) + `SteamEngine` đăng nhập/phiên (QR, credentials + Steam Guard, local attach, refresh-token resume, switch/logout, persona, auto-reconnect) và CLI headless `usm_cli` để chạy E2E thật: QR login lưu refresh token mã hoá → process mới auto-resume bằng token mà không cần quét lại.

**Architecture:** Bổ sung `services::{http, local_steam}` và `steam::{engine, credentials}` trên nền Task 1–9 đã có; `SteamEngine` sở hữu một CM session (`Arc<SteamClient>` + callback pump + task giữ kết nối), serialize đăng nhập bằng `tokio::sync::Mutex`, lưu refresh token qua `Storage` (vault AEAD). CLI `usm_cli` dựng `Storage`/`LocalSteam`/`SteamEngine` và expose lệnh cho E2E. Đây là **Plan 2/5**; roadmap cuối tài liệu.

**Tech Stack:** Rust 2021, reqwest 0.13 (`rustls`, `json`), quick-xml 0.43, wiremock 0.6 (dev), async-trait 0.1, steamkit-rs (vendored 1.0.2), qrcode 0.14, tokio current_thread, serde_json.

**Spec:** `docs/superpowers/specs/2026-12-21-rust-port-design.md`

## Global Constraints

- Chỉ thêm/sửa trong `rust/` (trừ plan/spec docs); không sửa `backend/` hay `src/` cũ.
- Không Electron/Tauri/WebKitGTK/browser, không HTTP server nội bộ.
- Secret (refresh token, cookies, Web API key) không plaintext trên đĩa, không log/print ra stdout/stderr; không hardcode credential/token.
- Mọi message/user-facing error tiếng Việt khi liệt kê trong spec/C# (`TranslateAuthError`, thông báo lỗi local); test so khớp nếu plan nêu.
- Dùng rustup toolchain: `export PATH="$HOME/.cargo/bin:$PATH"` (cargo 1.97.1). KHÔNG override model subagent (gateway không có). Commit trailer:
  `Co-Authored-By: Claude Code <noreply@anthropic.com>`
- Mỗi task: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` phải sạch; test TDD RED→GREEN; commit trên branch `feat/rust-port`.
- Steam protocol dùng `steamkit-rs` vendored tại `rust/vendor/steamkit-rs` (crate `steamkit`) + `steamkit-rs-protos` (`steamkit_protos::steam::*`); callback chỉ chạy khi gọi `run_wait_callbacks_timeout` trong pump task.
- Qr/credentials sessions phải có timeout (connect 12s, logon 20s, QR 3 phút, Guard device-confirm 25s), không treo vô hạn; cleanup client/task khi terminal.
- Live test: user có tài khoản Steam thật + `loginusers.vdf` local; QR login cần người quét Steam Mobile — implementer không block chờ người, chỉ verify khởi động/compile/unit; controller sẽ điều phối quét QR ở E2E cuối.

## Review Focus

1. **QR session lifecycle**: waiting → scanned → approved/expired/error; URL refresh không ghi đè terminal state; cancel/expiry trong 3 phút dừng task và disconnect client; nhiều QR session độc lập; không leak task/client.
2. **Logout/switch/disconnect races**: unexpected disconnect → auto-reconnect backoff 3/6/12/20s; logout/switch/QR cancel intentional phải huỷ reconnect và không để task cũ ghi đè session mới; `_sessionGate` serialize các logon đồng thời.
3. **Steam Guard prompts**: device_code/email_code/device_confirm; code sai → prompt lại với hint tương ứng; device_confirm chờ tối đa 25s rồi trả guard_required; không deadlock giữa prompt và completed; cancel cleanup.
4. **Linux local Steam**: `USM_STEAM_PATH` override; candidates `~/.steam/steam`, `~/.steam/root`, `~/.local/share/Steam`, Flatpak, Snap; loginusers.vdf thiếu/hỏng → rỗng không panic; sort MostRecent desc rồi Timestamp desc; `/proc` scan lỗi quyền/không có process → false.
5. **HTTP/XML failures**: timeout/non-2xx/XML hỏng/HTML thay XML → trả `None`/lỗi rõ ràng, không panic, không treo; logon vẫn thành công khi community XML lỗi; CLI exit code đúng và cleanup khi lỗi.

---

### Task 1: HTTP client module + deps

**Files:**
- Modify: `rust/Cargo.toml`
- Modify: `rust/src/services/mod.rs`
- Create: `rust/src/services/http.rs`
- Test: inline trong `http.rs`

**Interfaces:**
- Consumes: không.
- Produces:
  - `#[derive(Debug, Clone, thiserror::Error)] pub enum HttpError { #[error("timeout")] Timeout, #[error("http status {0}")] Status(u16), #[error("network: {0}")] Network(String), #[error("decode: {0}")] Decode(String) }`
  - `pub struct HttpClient` (Clone, cheap; wraps `reqwest::Client`), `impl Default`.
  - `pub fn new() -> Self` — UA `UltraSteamManager/1.1 (+https://github.com/uziii2208)`, timeout mặc định 25s.
  - `pub async fn get_text(&self, url: &str, timeout: std::time::Duration) -> Result<String, HttpError>` — non-2xx → `Status`; timeout → `Timeout`; lỗi mạng khác → `Network`.
  - `pub async fn get_json(&self, url: &str, timeout: std::time::Duration) -> Result<serde_json::Value, HttpError>` — parse JSON lỗi → `Decode`.
  - `pub async fn head_ok(&self, url: &str, timeout: std::time::Duration) -> bool` — HEAD, 2xx → true; lỗi gì cũng false.
  - `pub async fn get_text_with_cookie(&self, url: &str, cookie_header: &str, timeout: std::time::Duration) -> Result<String, HttpError>` (dùng cho Plan 3 card farmer; implement luôn, test với wiremock header match).
- Cargo changes: thêm `reqwest = { version = "0.13", default-features = false, features = ["rustls", "json"] }`, `quick-xml = "0.43"`, `async-trait = "0.1"`, dev-dep `wiremock = "0.6"`; `services/mod.rs` thêm `pub mod http;`.

- [ ] **Step 1: Viết test fail trước** trong `rust/src/services/http.rs` (dùng wiremock):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn get_text_and_user_agent_and_json() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/hello"))
            .and(header("user-agent", "UltraSteamManager/1.1 (+https://github.com/uziii2208)"))
            .respond_with(ResponseTemplate::new(200).set_body_string("xin chào"))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/data")).respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": true, "n": 3}))
        ).mount(&server).await;
        let http = HttpClient::new();
        let text = http.get_text(&format!("{}/hello", server.uri()), Duration::from_secs(2)).await.unwrap();
        assert_eq!(text, "xin chào");
        let json = http.get_json(&format!("{}/data", server.uri()), Duration::from_secs(2)).await.unwrap();
        assert_eq!(json["n"], 3);
    }

    #[tokio::test]
    async fn errors_map_to_status_timeout_and_decode() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/missing")).respond_with(ResponseTemplate::new(404))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/slow"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(300)).set_body_string("x"))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/bad-json"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server).await;
        let http = HttpClient::new();
        assert!(matches!(http.get_text(&format!("{}/missing", server.uri()), Duration::from_secs(2)).await, Err(HttpError::Status(404))));
        assert!(matches!(http.get_text(&format!("{}/slow", server.uri()), Duration::from_millis(50)).await, Err(HttpError::Timeout)));
        assert!(matches!(http.get_json(&format!("{}/bad-json", server.uri()), Duration::from_secs(2)).await, Err(HttpError::Decode(_))));
    }

    #[tokio::test]
    async fn head_ok_and_cookie_header() {
        let server = MockServer::start().await;
        Mock::given(method("HEAD")).and(path("/exists")).respond_with(ResponseTemplate::new(200))
            .mount(&server).await;
        Mock::given(method("HEAD")).and(path("/gone")).respond_with(ResponseTemplate::new(404))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/cookie")).and(header("cookie", "sessionid=abc; steamLoginSecure=xyz"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server).await;
        let http = HttpClient::new();
        assert!(http.head_ok(&format!("{}/exists", server.uri()), Duration::from_secs(2)).await);
        assert!(!http.head_ok(&format!("{}/gone", server.uri()), Duration::from_secs(2)).await);
        let body = http.get_text_with_cookie(&format!("{}/cookie", server.uri()), "sessionid=abc; steamLoginSecure=xyz", Duration::from_secs(2)).await.unwrap();
        assert_eq!(body, "ok");
    }
}
```

- [ ] **Step 2: Chạy test fail** — `cd rust && export PATH="$HOME/.cargo/bin:$PATH" && cargo test services::http::` → FAIL.
- [ ] **Step 3: Cập nhật Cargo.toml/mod.rs + implement `http.rs`** — map lỗi reqwest: `err.is_timeout()` → Timeout; `err.status()` khi gửi request (non-2xx) → Status; còn lại Network. `get_text_with_cookie` set `Cookie` header. Lưu ý: gọi `request.send().await`, rồi check `status().is_success()` trước khi đọc body.
- [ ] **Step 4: Chạy test + clippy/fmt** — `cargo test services::http:: && cargo clippy --all-targets -- -D warnings && cargo fmt --check` → PASS.
- [ ] **Step 5: Commit** — `git add rust/Cargo.toml rust/Cargo.lock rust/src/services/mod.rs rust/src/services/http.rs && git commit -m "feat(rust): add HTTP client service"` (trailer Co-Authored-By).

---

### Task 2: LocalSteam (Linux paths, loginusers, running check, community profile XML)

**Files:**
- Modify: `rust/src/services/mod.rs` (thêm `pub mod local_steam;`)
- Create: `rust/src/services/local_steam.rs`
- Test: inline trong `local_steam.rs`

**Interfaces:**
- Consumes: `crate::services::http::{HttpClient, HttpError}`, `crate::services::vdf::{parse_file, VdfNode}`, `crate::models::LocalSteamAccountCandidate`.
- Produces:
  - `pub struct LocalSteam` (interior caches `Mutex`, cheap `new`).
  - `pub fn new(http: HttpClient) -> Self`
  - `pub fn new_with_clock(http: HttpClient) -> Self` không cần; test dùng pure helpers bên dưới.
  - `pub fn resolve_steam_install_path_with(get_env: impl Fn(&str) -> Option<String>, home: Option<&std::path::Path>) -> Option<PathBuf>` — thứ tự: env `USM_STEAM_PATH` (nếu là dir tồn tại → trả về); `$STEAM_HOME`/`$STEAM_PATH` nếu có? spec chỉ định `USM_STEAM_PATH` (test override) + candidates dưới home: `.steam/steam`, `.steam/root`, `.local/share/Steam`, `.var/app/com.valvesoftware.Steam/.local/share/Steam`, `snap/steam/common/.local/share/Steam`; chỉ nhận dir tồn tại. Trả path đầu tiên match.
  - `pub fn is_steam_running_in_proc(proc_root: &std::path::Path) -> bool` — duyệt các entry thư mục số trong `proc_root` (vd `/proc`), đọc `<pid>/comm` (trim) == `"steam"`; bỏ qua lỗi; test với tempdir giả `/proc` (`123/comm` = "steam").
  - `pub fn parse_login_users(root: &VdfNode) -> Vec<LocalSteamAccountCandidate>` — lấy node `users` hoặc root; mỗi child key parse `u64 >= 76561197960265728`; `AccountName`/`PersonaName` (fallback account_name), `MostRecent` bool, `Timestamp` i64; trả chưa sort? Định nghĩa: trả sorted MostRecent desc rồi Timestamp desc luôn (dùng bởi candidates).
  - `pub fn parse_profile_xml(xml: &str) -> (Option<String>, Option<String>)` — parse `<steamID>` và `<avatarFull>` (fallback `<avatarMedium>`), trim, rỗng → None; XML hỏng → (None, None), không panic. Dùng `quick_xml::Reader`.
  - `impl LocalSteam`:
    - `pub fn steam_install_path(&self) -> Option<PathBuf>` — cache 30s (Mutex<Option<(Instant, Option<PathBuf>)>>), gọi `resolve_steam_install_path_with(|k| std::env::var(k).ok(), dirs::home_dir().as_deref())`.
    - `pub fn is_steam_installed(&self) -> bool`
    - `pub fn is_steam_running(&self) -> bool` — cache 6s, gọi `is_steam_running_in_proc(Path::new("/proc"))`.
    - `pub fn local_account_candidates(&self) -> Vec<LocalSteamAccountCandidate>` — đọc `<steam_path>/config/loginusers.vdf`; thiếu/không đọc được → vec![]; parse qua `vdf::parse_file` rồi `parse_login_users`. Không gọi mạng ở đây (avatar enrichment là async method).
    - `pub async fn fetch_community_profile_xml(&self, steam_id: &str) -> (Option<String>, Option<String>)` — cache memory theo steam_id nếu có avatar; GET `https://steamcommunity.com/profiles/{steam_id}/?xml=1` timeout 4s qua `self.http.get_text`; lỗi → (None, None); parse qua `parse_profile_xml`; lưu cache nếu có ít nhất 1 field.
- Tests: fixture loginusers.vdf (2 users, một MostRecent 1, timestamp), helper `resolve_steam_install_path_with` với temp dirs + fake env closure (test USM_STEAM_PATH override, fallback `.local/share/Steam`, none), `is_steam_running_in_proc` với tempdir, `parse_profile_xml` valid + XML entities + malformed. (Không cần wiremock ở task này.)

- [ ] **Step 1: Viết test fail trước** — gồm:
```rust
#[test]
fn login_users_sorted_and_filtered() {
    let vdf = r#""users" {
        "76561198000000001" { "AccountName" "old" "PersonaName" "Old" "MostRecent" "0" "Timestamp" "100" }
        "76561198000000002" { "AccountName" "recent" "PersonaName" "Recent" "MostRecent" "1" "Timestamp" "50" }
        "not-a-steamid" { "AccountName" "junk" }
    }"#;
    let root = crate::services::vdf::parse(vdf);
    let users = parse_login_users(&root);
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].steam_id, "76561198000000002");
    assert!(users[0].most_recent);
    assert_eq!(users[1].account_name, "old");
}
#[test]
fn profile_xml_parses_entities_and_errors() {
    let (p, a) = parse_profile_xml("<profile><steamID>Nguy&#x1ec5;n &amp; An</steamID><avatarMedium>http://m.jpg</avatarMedium><avatarFull>https://a.jpg</avatarFull></profile>");
    assert_eq!(p.as_deref(), Some("Nguyễn & An"));
    assert_eq!(a.as_deref(), Some("https://a.jpg"));
    assert_eq!(parse_profile_xml("<html>not xml"), (None, None));
    assert_eq!(parse_profile_xml("<profile><steamID>  </steamID></profile>"), (None, None));
}
#[test]
fn steam_path_resolution_and_proc_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let forced = tmp.path().join("forced");
    std::fs::create_dir_all(&forced).unwrap();
    let forced_str = forced.to_string_lossy().to_string();
    let got = resolve_steam_install_path_with(|k| (k == "USM_STEAM_PATH").then(|| forced_str.clone()), None);
    assert_eq!(got.as_deref(), Some(forced.as_path()));
    assert_eq!(resolve_steam_install_path_with(|_| None, None), None);

    let proc_root = tempfile::tempdir().unwrap();
    let pid = proc_root.path().join("4242");
    std::fs::create_dir_all(&pid).unwrap();
    std::fs::write(pid.join("comm"), "steam\n").unwrap();
    assert!(is_steam_running_in_proc(proc_root.path()));
    std::fs::write(pid.join("comm"), "bash\n").unwrap();
    assert!(!is_steam_running_in_proc(proc_root.path()));
}
```
(Thêm test fallback home `.local/share/Steam` bằng tempdir.)

- [ ] **Step 2: Chạy test fail** — `cargo test services::local_steam::` → FAIL.
- [ ] **Step 3: Implement `local_steam.rs` + thêm `pub mod local_steam;`** — quick-xml reader: `read_event`/`Event::Start|Empty|Text|End`; decode entity bằng `e.unescape()` (API quick-xml 0.43: `BytesText::unescape()` hoặc `xml_content()`; implementer kiểm tra docs/source crate). Không dùng unwrap trên input.
- [ ] **Step 4: Test + lint** — `cargo test services::local_steam:: && cargo clippy --all-targets -- -D warnings && cargo fmt --check` → PASS.
- [ ] **Step 5: Commit** — `git add rust/src/services/mod.rs rust/src/services/local_steam.rs && git commit -m "feat(rust): add Linux LocalSteam detection and profile XML"` (trailer).

---

### Task 3: SteamEngine session core + QR login

**Files:**
- Modify: `rust/src/steam/mod.rs` (thêm `pub mod engine;`)
- Create: `rust/src/steam/engine.rs`
- Test: inline trong `engine.rs`

**Interfaces:**
- Consumes: `models::{AccountProfile, AppPreferences, LocalSteamAccountCandidate, AUTH_MODE_LOCAL, AUTH_MODE_STEAMKIT, normalize_persona_state}`, `storage::Storage`, `services::local_steam::LocalSteam`, `steamkit` + `steamkit_protos`.
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Serialize)] #[serde(tag = "state", rename_all = "snake_case")] pub enum QrLoginState { Waiting { challenge_url: String }, Scanned { challenge_url: String }, Approved { account: AccountProfile }, Expired { message: String }, Error { message: String } }` — giữ đúng chuỗi state `waiting/scanned/approved/expired/error` khi serialize (dùng `rename_all = "lowercase"` thay vì snake_case vì chỉ 1 từ; fields camelCase `#[serde(rename_all = "camelCase")]` trên variant fields? Dùng `#[serde(tag = "state", rename_all = "lowercase")]` và field `challengeUrl`/`account`/`message` bằng `#[serde(rename = "challengeUrl")]`).
  - `impl QrLoginState { pub fn waiting(url: &str) -> Self; pub fn on_url_changed(&mut self, new_url: &str); pub fn mark_scanned(&mut self, current_url: &str); pub fn is_terminal(&self) -> bool }` — terminal = approved/expired/error; `on_url_changed` bỏ qua nếu terminal, giữ state hiện tại (waiting/scanned) với url mới; `mark_scanned` chỉ đổi waiting → scanned.
  - `#[derive(Debug, Clone, PartialEq, Serialize)] #[serde(tag = "status", rename_all = "snake_case")] pub enum LoginResponse { Authenticated { account: AccountProfile }, GuardRequired { #[serde(rename="pendingId")] pending_id: String, #[serde(rename="guardKind")] guard_kind: String, hint: Option<String> }, Error { message: String } }` (JSON khớp C#: `{"status":"authenticated","account":...}`, `guard_required`, `error`).
  - `#[derive(Debug, Clone, Serialize)] pub struct QrLoginStart { #[serde(rename="sessionId")] pub session_id: String, #[serde(rename="challengeUrl")] pub challenge_url: String }`
  - `#[derive(Debug, thiserror::Error)] pub enum EngineError { #[error(transparent)] Storage(#[from] StorageError), #[error("{0}")] Local(String), #[error("{0}")] Steam(String), #[error("{0}")] Timeout(String), #[error("Chưa đăng nhập tài khoản Steam.")] NotLoggedIn }`
  - `pub struct SteamEngine` với:
    - `pub fn new(storage: Arc<Storage>, local_steam: Arc<LocalSteam>) -> Arc<Self>`
    - `pub async fn initialize_and_auto_resume(self: &Arc<Self>) -> Result<Option<AccountProfile>, EngineError>` — nếu active key trong storage: record local → `select_local_account(Some(steam_id))`; record steamkit → decrypt token → `logon_with_refresh_token(username, token, Some(profile))`; lỗi token/network trả `Err` nhưng giữ saved accounts; không có active key → Ok(None).
    - `pub fn active_account(&self) -> Option<AccountProfile>`
    - `pub fn saved_accounts(&self) -> Vec<AccountProfile>`
    - `pub fn is_cm_logged_on(&self) -> bool`
    - `pub fn cm_steam_id(&self) -> Option<u64>`
    - `pub fn is_steam_installed(&self) -> bool`, `pub fn is_steam_running(&self) -> bool`
    - `pub async fn start_qr_login(self: &Arc<Self>) -> Result<QrLoginStart, EngineError>` — tạo ephemeral `SteamClient`, pump, connect timeout 12s, `AuthSessionDetails { device_friendly_name: Some("Ultra Steam Manager"), is_persistent_session: true, website_id: Some("Client"), ..new() }`, `begin_auth_session_via_qr`; session_id random hex 32 ký tự (getrandom); lưu context vào map; spawn task poll `qr.poll_auth_session_status()`/`polling_wait_for_result` với giới hạn 3 phút, interval clamp 2–5s, watcher `challenge_url_changed()` cập nhật state; khi có `AuthPollResult` → `logon_with_refresh_token(account_name, refresh_token, None)` → Approved(account); lỗi auth Expired/FileNotFound/Timeout → Expired("Mã QR đã hết hạn."); lỗi khác → Error(format!("Lỗi xác thực Steam: ...")); cleanup ephemeral client + tasks. Trước khi tạo mới dọn các QR session terminal cũ. Trả QrLoginStart ngay sau khi có challenge URL.
    - `pub fn qr_status(&self, session_id: &str) -> QrLoginState` — không tìm thấy → Expired("Không tìm thấy phiên QR hoặc phiên đã hết hạn.").
    - `pub fn cancel_qr_login(&self, session_id: &str)` — terminal Expired("Đã hủy phiên QR.") + cancel token + cleanup.
    - `pub async fn logon_with_refresh_token(self: &Arc<Self>, username: &str, refresh_token: &str, hint: Option<AccountProfile>) -> Result<AccountProfile, EngineError>` — dùng `session_gate` mutex; teardown session cũ; tạo `SteamClient`, đăng ký callbacks (`ConnectedCallback` → `SteamUser::log_on(&LogOnDetails{ username: Some(username), access_token: Some(refresh_token), should_remember_password: true, ..Default::default() })`; `LoggedOnCallback` → OK/Err; `AccountInfoCallback` → persona; `LicenseListCallback` → lưu licenses trong EngineState (cho Plan 3); `PlayingSessionStateCallback` → cờ blocked; `DisconnectedCallback` → nếu logged-on & không intentional → schedule reconnect). Spawn pump task + anti-away task (mỗi 45s nếu prefs.anti_away & logged on → `steam_friends.set_persona_state(map_persona_state(active.persona_state))`). Chờ LoggedOn tối đa 20s. Lấy steam_id từ callback `client_steam_id()` (fallback `steam_user.steam_id()`); gọi `local_steam.fetch_community_profile_xml(steam_id_str)` (lỗi không fail); persona ưu tiên callback AccountInfo → `steam_friends.get_persona_name()` → XML → hint → username; key `steamkit:{steam_id}`; persona_state normalize từ hint/stored; upsert storage với refresh_token; set active + session state; return profile. Nếu lỗi: teardown, trả EngineError::Steam/Timeout.
    - `pub async fn select_local_account(self: &Arc<Self>, steam_id: Option<&str>) -> Result<AccountProfile, EngineError>` — session_gate; teardown CM; lấy candidates từ local_steam; nếu steam_id None chọn candidate đầu (MostRecent) hoặc lỗi Local("Không tìm thấy tài khoản Steam nào trên máy tính này."); nếu có id nhưng không tìm thấy vẫn tạo profile với persona=steam_id/username=steam_id (giống C#) hoặc lỗi? Theo C# `SelectLocalAccountAsync`: candidates match optional, vẫn tạo profile với steam_id. Giữ C#: persona/username fallback id; nếu avatar thiếu → fetch profile XML; key `local:{steam_id}`; mode local; upsert storage no token; active.
    - `pub async fn switch_account(self: &Arc<Self>, key: &str) -> Result<AccountProfile, EngineError>` — record từ storage (không có → Local("Không tìm thấy phiên đã lưu cho tài khoản này.")); local → select_local_account; steamkit → decrypt token → logon_with_refresh_token; token thiếu → Steam("Phiên đăng nhập đã hết hạn, vui lòng đăng nhập lại.").
    - `pub async fn logout_account(self: &Arc<Self>, key: Option<&str>) -> Result<Option<AccountProfile>, EngineError>` — key mặc định active key; remove account; nếu là active: teardown CM (intentional; cancel reconnect), active=None; storage active key giờ trỏ account khác (nếu có) → thử switch_account(next) và trả kết quả, lỗi → Ok(None) như C#; nếu không phải active chỉ remove và trả active hiện tại.
    - `pub fn update_presence(&self, persona_state: &str, custom_status: Option<&str>) -> Result<AccountProfile, EngineError>` — Err(NotLoggedIn) nếu chưa active; normalize persona; trim custom (rỗng → None); cập nhật active + `storage.upsert_account(&profile, None)`; nếu CM logged on → `steam_friends.set_persona_state(map_persona_state(...))` (bỏ qua lỗi? theo C# không catch; map lỗi Steam). Trả profile.
    - `pub async fn shutdown(self: &Arc<Self>)` — set intentional, cancel QR/reconnect/pump/anti-away tasks, log_off + disconnect client.
  - Hàm thuần testable: `pub fn reconnect_backoff_secs() -> [u64; 4] { [3, 6, 12, 20] }`; `pub fn map_persona_state(input: &str) -> EPersonaState` (dùng enum phù hợp của steamkit/protos; test 7 giá trị + default Online); `fn translate_logon_error(result: EResult, fallback: &str) -> String` (nếu trùng Task 4 thì đặt ở credentials? Đặt `pub fn translate_auth_error(result: EResult, fallback: &str) -> String` trong engine.rs để Task 4 dùng lại — mapping: InvalidPassword → "Sai tên đăng nhập hoặc mật khẩu Steam.", AccountNotFound → "Không tìm thấy tài khoản Steam này.", RateLimitExceeded → "Quá nhiều lần thử đăng nhập. Vui lòng đợi ít phút rồi thử lại.", TwoFactorCodeMismatch → "Mã Steam Guard không chính xác.", InvalidLoginAuthCode → "Mã xác thực email không chính xác.", Expired → "Phiên xác thực đã hết hạn.", default → format!("Đăng nhập thất bại ({result:?}): {fallback}")); test mapping.
- Tests inline: `QrLoginState` transitions (waiting → changed url; scanned; terminal not overwritten; mark_scanned only waiting); `map_persona_state`; `translate_auth_error`; `reconnect_backoff_secs`. (Live auth test ở Task 5 CLI.)
- API hints: vendored crate source tại `rust/vendor/steamkit-rs`; callbacks enum paths: `steamkit::steam::steam_client::callbacks::ConnectedCallback`, `steamkit::steam::handlers::steam_user::callbacks::{LoggedOnCallback, AccountInfoCallback, PlayingSessionStateCallback}` (kiểm tra tên chính xác trong `callbacks.rs`), `steamkit::steam::handlers::steam_apps::callbacks::LicenseListCallback`, `steamkit::steam::steam_client::callbacks::DisconnectedCallback` (`is_user_initiated()`?). `client.subscribe::<T>(Box::new(...))` returns `SubscriptionId`; `client.unsubscribe(id)`. `connect(None)` sync; pump `run_wait_callbacks_timeout(Duration::from_millis(500))`. `client.authentication().begin_auth_session_via_qr(&details).await`; `qr.poll_auth_session_status().await`; `qr.challenge_url_changed()` broadcast. Multi-thread safe: use `tokio::sync::Mutex` for session gate/state; don't hold locks across await except session_gate intentionally around whole logon? C# holds session gate across logon; OK use tokio Mutex guard across await but avoid calling methods that re-lock same mutex. QR start doesn't need session_gate except cleanup.

- [ ] **Step 1: Viết test fail trước** cho các hàm thuần + state transitions; run `cargo test steam::engine::` RED.
- [ ] **Step 2: Implement `engine.rs` + `pub mod engine;`**; compile against vendored steamkit API; fix API names by reading vendored source.
- [ ] **Step 3: Test + clippy + fmt** → PASS.
- [ ] **Step 4: Commit** — `git add rust/src/steam/mod.rs rust/src/steam/engine.rs && git commit -m "feat(rust): add SteamEngine session core with QR login and refresh-token resume"` (trailer).

---

### Task 4: Credentials login + Steam Guard authenticator

**Files:**
- Modify: `rust/src/steam/mod.rs` (thêm `pub mod credentials;`)
- Create: `rust/src/steam/credentials.rs`
- Test: inline trong `credentials.rs`

**Interfaces:**
- Consumes: `SteamEngine`/`LoginResponse` (Task 3), `translate_auth_error`, `steamkit`, `steamkit_protos`, `async-trait`.
- Produces:
  - `pub struct InteractiveGuardAuthenticator` implement `steamkit::steam::authentication::i_authenticator::IAuthenticator` (`#[async_trait]`):
    - `pub fn new(username: String) -> Arc<Self>`? Định nghĩa `pub fn new(username: String) -> Self`; fields `pending_id: String` (random hex 32), `username: String`, `state: Mutex<GuardInner>` với `guard_kind: String` (default "device_code"), `code_tx: Option<oneshot::Sender<String>>`, `prompt: Option<(String, Option<String>)>`; `notify: tokio::sync::Notify`, `completed: Mutex<Option<Result<AccountProfile, String>>>`? Không cần completed trong authenticator; engine quản lý. Implement trait methods:
      - `get_device_code(previous_code_was_incorrect)`: set guard_kind "device_code"; tạo oneshot channel, lưu sender; set prompt `("device_code", hint)` với hint = nếu incorrect "Mã Steam Guard không chính xác, vui lòng nhập mã mới." else "Nhập mã Steam Guard 5 ký tự từ ứng dụng Steam Mobile."; notify_waiters(); chờ rx (nếu cancelled → Err(SteamError::...)? trả `Err(SteamError::InvalidArgument("cancelled"))` hoặc dùng tokio::select với CancellationToken). Trả code.
      - `get_email_code(email, previous)`: guard_kind "email_code"; hint = nếu incorrect format!("Mã email trước đó không đúng ({email}).") else email.to_string().
      - `accept_device_confirmation()`: guard_kind "device_confirm"; prompt = ("device_confirm", Some("Chấp thuận đăng nhập trên Steam Mobile hoặc nhập mã Guard 5 ký tự.")); notify; trả Ok(true).
    - `pub fn pending_id(&self) -> &str`, `pub fn current_guard_kind(&self) -> String`, `pub fn provide_code(&self, code: String) -> bool` (gửi vào code_tx nếu có; true nếu gửi được), `pub async fn wait_prompt(&self) -> (String, Option<String>)` (chờ notify; lấy prompt hiện tại; cần xử lý race không mất notify: dùng loop kiểm tra `prompt` có giá trị + generation/sequence; engine await sau khi bắt đầu auth nên prompt có thể set trước — lưu `last_prompt` và `prompt_seq` hoặc dùng `tokio::sync::watch` channel tốt hơn: `prompt_tx: watch::Sender<Option<(String, Option<String>)>>`; engine `let mut rx = auth.prompt_rx();` trước khi start, `rx.changed().await` thấy Some; đơn giản hoá: authenticator giữ `watch::Sender<Option<GuardPrompt>>`, method `pub fn subscribe_prompt(&self) -> watch::Receiver<Option<GuardPrompt>>`). Dùng `watch` để tránh lost-notify; khi provide code reset prompt? Không cần; engine chờ watch changed với value mới; guard_kind/kode.
      - Định nghĩa `#[derive(Debug, Clone, PartialEq)] pub struct GuardPrompt { pub guard_kind: String, pub hint: Option<String> }`.
  - `impl SteamEngine` (trong credentials.rs):
    - `pub async fn login_with_credentials(self: &Arc<Self>, username: &str, password: &str) -> LoginResponse`:
      - rỗng username/password → `Error { message: "Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu Steam." }`.
      - ephemeral SteamClient + pump; subscribe Connected/Disconnected; connect; wait Connected 12s (timeout → Error "Hết thời gian kết nối tới Steam CM." / lỗi → Error("Không thể kết nối tới Steam CM.")).
      - tạo `Arc<InteractiveGuardAuthenticator>`, subscribe prompt watch trước; `client.authentication().begin_auth_session_via_credentials(&AuthSessionDetails { username: Some(trim), password: Some(password.to_string()), is_persistent_session: true, device_friendly_name: Some("Ultra Steam Manager"), website_id: Some("Client"), authenticator: Some(auth.clone() as Arc<dyn IAuthenticator>), ..new() }).await`; lỗi AuthenticationException → translate_auth_error; lỗi khác → Error(msg).
      - Lưu pending session map: key pending_id → GuardSession { authenticator: Arc, auth_session: CredentialsAuthSession (clone? check type Clone), client: Arc<SteamClient>, cts, completed: Arc<tokio::sync::Mutex<Option<Result<AccountProfile, String>>>> + Notify, game? }; `CredentialsAuthSession` có thể không Clone → bọc trong Arc.
      - Spawn poll task: `cred_session.polling_wait_for_result(cancel_token).await` → Ok(AuthPollResult) → `logon_with_refresh_token(account_name (fallback username), refresh_token, None).await` → set completed + notify; Err(AuthenticationException) → translate; Err other; finally remove pending map? Nếu remove ngay khi completed, submit_guard không tìm thấy nữa — OK nhưng engine login_with_credentials cần chờ; giữ completed/notify clone; xoá pending entry khi terminal (sau khi set completed) như C# `_pendingGuards.TryRemove` in finally. Lưu ý: khi background poll task bắt đầu, nó sẽ chờ/authenticator prompt. Race: `login_with_credentials` chờ `select!` giữa completed.notified() và prompt_rx.changed() (prompt Some). Nếu completed đã Some → Authenticated; nếu prompt Some → GuardRequired{pending_id, kind, hint}. Timeout tổng? Không có timeout tổng trong C# ngoài connect; nhưng nếu Steam không trả prompt/completed thì treo — thêm timeout 30s? Làm theo C#: chờ một trong hai; guard prompt có thể tự đến; giữ.
      - Map pending_id generated random hex (getrandom) cho mỗi lần login; GuardSession chứa auth_session Arc, authenticator Arc, completed watch (dùng `tokio::sync::watch::channel(None)`? Kết quả AccountProfile clone; simpler: `Arc<Mutex<Option<Result<AccountProfile,String>>>>` + `Notify`).
    - `pub async fn submit_guard_code(self: &Arc<Self>, pending_id: &str, code: Option<&str>) -> LoginResponse`:
      - pending không tồn tại → Error("Phiên xác thực Steam Guard không tồn tại hoặc đã hoàn tất.").
      - trim code.
      - Nếu `current_guard_kind == "device_confirm"`: nếu code nonempty và auth_session có → `send_steam_guard_code(code, EAuthSessionGuardType::KEAuthSessionGuardTypeDeviceCode).await` (map lỗi translate); chờ completed hoặc timeout 25s (tokio::time::timeout) → nếu completed → Authenticated/Error; timeout → GuardRequired{pending_id, "device_confirm", Some("Đang chờ xác nhận trên ứng dụng Steam Mobile...")}.
      - Nếu code rỗng → Error("Vui lòng nhập mã Steam Guard.").
      - Lấy `prompt_rx` trước khi `provide_code`; gọi `authenticator.provide_code(trimmed)`; nếu false → Error("Không thể gửi mã Steam Guard."); chờ `select!` completed vs prompt_rx.changed() → nếu completed → Authenticated/Error; nếu prompt mới → GuardRequired với kind/hint mới; trả.
  - Tests: `InteractiveGuardAuthenticator` device code flow (spawn get_device_code, await prompt watch Some device_code+hint, provide_code("8K4X9"), assert future Ok("8K4X9")); email code hint email + incorrect hint; device confirmation prompt kind; `provide_code` returns false when no pending code.
- Ghi chú: nếu `CredentialsAuthSession` không Clone → `Arc<CredentialsAuthSession>`; `send_steam_guard_code` có signature kiểm tra trong vendored `credentials_auth_session.rs`.

- [ ] **Step 1: Viết test fail trước** cho authenticator + (nếu tách được) state helpers; run RED.
- [ ] **Step 2: Implement `credentials.rs` + `pub mod credentials;`**; compile với vendored API.
- [ ] **Step 3: Test + lint** → PASS.
- [ ] **Step 4: Commit** — `git add rust/src/steam/mod.rs rust/src/steam/credentials.rs && git commit -m "feat(rust): add credentials login with interactive Steam Guard prompts"` (trailer).

---

### Task 5: Headless CLI `usm_cli` + live E2E

**Files:**
- Create: `rust/src/bin/usm_cli.rs`
- Create: `rust/README.md` (append section Plan 2 CLI/E2E)
- Test: unit test `parse_cli_args` trong `usm_cli.rs`; live manual E2E.

**Interfaces:**
- Consumes: `ultra_steam_manager::{models::*, secrets::SecretVault, storage::{Storage, default_data_dir}, services::{http::HttpClient, local_steam::LocalSteam}, steam::engine::{SteamEngine, QrLoginStart, QrLoginState, LoginResponse}}`.
- Produces:
  - CLI usage:
    ```
    usm_cli [--data-dir <path>] <command>
    commands:
      login qr
      login local [--steam-id <id>]
      accounts
      status
      switch <key>
      logout [key]
      persona <Online|Busy|Away|Snooze|LookingToTrade|LookingToPlay|Invisible> [--custom <text>]
    ```
    `--data-dir` có thể xuất hiện trước hoặc sau command; mặc định `default_data_dir()`.
  - `#[derive(Debug, PartialEq)] enum CliCommand { LoginQr, LoginLocal { steam_id: Option<String> }, Accounts, Status, Switch { key: String }, Logout { key: Option<String> }, Persona { state: String, custom: Option<String> } }`
  - `fn parse_cli_args(args: &[String]) -> Result<(Option<PathBuf>, CliCommand), String>` — lỗi message rõ; test parse đủ cases (thiếu arg, state sai? validation state ở runtime, parse chỉ cần non-empty; test `--data-dir` trước/sau).
  - `fn render_qr(url: &str) -> Option<String>` — qrcode render unicode (giống steam_spike) để in terminal.
  - `async fn run(...)`; main trả ExitCode (0 ok, 1 runtime error, 2 usage).
  - Setup: `Vault::open(&data_dir)` (nếu env `USM_VAULT_BACKEND` unset vẫn thử keyring/fallback; lỗi → stderr + exit 1); `Storage::new(data_dir.clone(), Arc::new(vault))`; `HttpClient::new()`; `LocalSteam::new(http.clone())`; `SteamEngine::new(storage, local_steam)`.
  - Command behavior:
    - `login qr`: `engine.start_qr_login().await`; in `QR URL: {challenge_url}` + QR; loop mỗi 1s `engine.qr_status(&session_id)`; khi `challenge_url` đổi → in lại URL + QR; khi Approved → in account JSON (pretty) rồi `engine.shutdown().await`, exit 0; Expired/Error → in state JSON ra stderr, exit 1; timeout 180s → cancel + exit 1. Không in token.
    - `login local`: `engine.select_local_account(steam_id.as_deref())` → in account JSON; shutdown; exit 0; lỗi → stderr exit 1.
    - `accounts`: `storage.saved_account_profiles()` + `storage.active_account_key()` + `engine.is_steam_installed()` + `engine.is_steam_running()` → JSON `{"activeAccountKey":..., "savedAccounts":[...], "isSteamInstalled":..., "isSteamRunning":...}`; không cần logon; exit 0.
    - `status`: `engine.initialize_and_auto_resume().await`; nếu Err → in JSON `{"error": "..."}` stderr? Định nghĩa: in JSON `{"activeAccount": ..., "isCmLoggedOn": ..., "savedAccounts": [...], "steamInstalled": ..., "steamRunning": ...}` ra stdout kể cả khi auto-resume lỗi, thêm `"resumeError": "..."` nếu lỗi; exit 0 nếu resume ok hoặc không có active account, exit 1 nếu có active account nhưng resume lỗi. (Chọn rõ để E2E ổn định.) shutdown; exit.
    - `switch key`: engine.switch_account → JSON account; lỗi exit 1.
    - `logout [key]`: engine.logout_account(key) → JSON `{"activeAccount": ...}` (null nếu none); exit 0.
    - `persona state [--custom text]`: engine.update_presence → JSON account; lỗi exit 1.
  - Logging: chỉ in JSON cho kết quả; lỗi ra stderr; không debug-print AppPreferences/secret.
- Unit tests `parse_cli_args`:
```rust
#[test]
fn parses_all_cli_commands() {
    let p = |v: &[&str]| parse_cli_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(p(&["login", "qr"]).unwrap(), (None, CliCommand::LoginQr));
    assert_eq!(p(&["--data-dir", "/tmp/d", "login", "local", "--steam-id", "765"]).unwrap(),
               (Some(PathBuf::from("/tmp/d")), CliCommand::LoginLocal { steam_id: Some("765".into()) }));
    assert_eq!(p(&["accounts"]).unwrap(), (None, CliCommand::Accounts));
    assert_eq!(p(&["status"]).unwrap(), (None, CliCommand::Status));
    assert_eq!(p(&["switch", "local:1"]).unwrap(), (None, CliCommand::Switch { key: "local:1".into() }));
    assert_eq!(p(&["logout"]).unwrap(), (None, CliCommand::Logout { key: None }));
    assert_eq!(p(&["persona", "Away", "--custom", "Đang treo game"]).unwrap(),
               (None, CliCommand::Persona { state: "Away".into(), custom: Some("Đang treo game".into()) }));
    assert!(p(&[]).is_err());
    assert!(p(&["login"]).is_err());
    assert!(p(&["--data-dir"]).is_err());
}
```
- [ ] **Step 1: Viết unit test fail** `parse_cli_args`; run `cargo test --bin usm_cli` RED.
- [ ] **Step 2: Implement `usm_cli.rs`** (copy QR render helper từ `steam_spike.rs`, không import chéo bin).
- [ ] **Step 3: Build/test/lint** — `cargo test --bin usm_cli && cargo clippy --all-targets -- -D warnings && cargo fmt --check` → PASS.
- [ ] **Step 4: Live E2E (local mode, không cần người)** với data dir tạm:
```bash
cd rust && export PATH="$HOME/.cargo/bin:$PATH"
rm -rf /tmp/usm-e2e && export USM_DATA_DIR=/tmp/usm-e2e USM_VAULT_BACKEND=file
cargo run --bin usm_cli -- accounts
cargo run --bin usm_cli -- login local
cargo run --bin usm_cli -- status          # process mới: auto-resume local account
cargo run --bin usm_cli -- persona Away
cargo run --bin usm_cli -- accounts
cargo run --bin usm_cli -- logout
```
Expected: `login local` in JSON account (nếu máy có `loginusers.vdf`; nếu không có candidate → lỗi tiếng Việt rõ, ghi nhận); `status` process mới có activeAccount và không lỗi; `persona` cập nhật `personaState="Away"`; `logout` activeAccount null. Kiểm tra `/tmp/usm-e2e/secrets.key` mode 0600, không có token plaintext.
- [ ] **Step 5: Live E2E QR (cần người quét)** — ghi rõ lệnh vào report/README; implementer KHÔNG block chờ người:
```bash
rm -rf /tmp/usm-e2e-qr && export USM_DATA_DIR=/tmp/usm-e2e-qr USM_VAULT_BACKEND=file
cargo run --bin usm_cli -- login qr
# sau khi quét & approve: in account JSON; process kết thúc
cargo run --bin usm_cli -- status   # process mới auto-resume từ refresh token đã lưu mã hoá, isCmLoggedOn=true
```
(Controller sẽ chạy và nhờ user quét QR ở bước E2E cuối; implementer chỉ verify binary in QR URL + chờ tới timeout 180s với exit 1 nếu không ai quét, hoặc dừng sớm bằng Ctrl-C test? Không bắt buộc.) Implementer verify thêm: sau khi `login local` chạy, file `sessions.json` không chứa token plaintext (local không có token); QR path sẽ test token encryption qua unit storage tests.
- [ ] **Step 6: Cập nhật `rust/README.md`** thêm phần "Headless CLI (Phase 2)" với các lệnh trên + ghi chú `USM_DATA_DIR`, `USM_STEAM_PATH`, `USM_VAULT_BACKEND=file`.
- [ ] **Step 7: Commit** — `git add rust/src/bin/usm_cli.rs rust/README.md && git commit -m "feat(rust): add headless usm_cli for login/session E2E"` (trailer).

---

## Self-Review

- **Spec coverage (Phase 2 phần spec):** HTTP client (§5.3), LocalSteam Linux paths/loginusers/running/profile XML (§5.6), QR/credentials+Guard login, refresh-token logon, auto-resume, switch/logout, persona, anti-away, reconnect backoff, session persistence/secret vault (§5.5), CLI E2E + headless (§5.2). Các phần còn lại (library merge/PICS/Web API, SAM raw stats, idling, free games, artwork, Discord RPC, automation, egui UI, RAM measurement) thuộc Plan 3–5.
- **Type consistency:** `HttpError` variants dùng thống nhất; `LocalSteamAccountCandidate` từ models; `QrLoginState`/`LoginResponse` JSON camelCase; `EngineError` bọc `StorageError`; `SecretVault`/`Storage` API từ Phase 1 dùng đúng; `translate_auth_error` định nghĩa ở Task 3 và dùng lại Task 4.
- **Test for Review Focus:** (1) Task 3 QrLoginState transitions + live QR timeout; (2) Task 3 session gate/intentional disconnect logic + Task 5 E2E; (3) Task 4 authenticator prompt/provide tests + device_confirm timeout code path; (4) Task 2 pure tests path/loginusers/proc/XML; (5) Task 1 wiremock timeout/status/decode + Task 2 XML error → None.
- **Proportion:** interfaces + test assertions + rules; không chép full implementation.

## Roadmap các plan tiếp theo

- **Plan 3 — Steam data core headless:** library merge (Unified `Player.GetOwnedGames`, PICS licenses/product info, Web API/Community XML, local ACF/stats), SAM get/commit/reset (raw GetUserStats/StoreUserStats2, temp game session, CRC retry, Web API/local fallback), idling 32-slot rotation + heartbeat + kick session + free license, free games radar + claim, artwork 4-tier; mở rộng `usm_cli` (`library`, `sam`, `sam-unlock`, `idle`, `free-games`, `claim`, `art`) + E2E live (dùng token đã lưu từ Plan 2).
- **Plan 4 — Background services headless:** Discord RPC (Unix socket), Timed Unlocker, Card Farmer; CLI commands/status + tests.
- **Plan 5 — egui UI + polish:** Core actor Command/Event, egui app shell/themes/fonts/ambient canvas/tray, tất cả views & i18n, global search, settings; parity audit, đo RSS, README-vi, packaging notes.