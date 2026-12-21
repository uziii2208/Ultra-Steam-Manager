# Rust Port — Phase 1: Foundation & Steam Protocol Spike — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Dựng crate Rust `ultra-steam-manager` với models/storage/vault/VDF/binary-KV-SAM-schema/search được test đầy đủ, cộng một CLI spike chứng minh `steamkit-rs` đăng nhập Steam (anonymous + QR) và gửi raw `ClientGetUserStats` hoạt động thật trên Ubuntu.

**Architecture:** Một Cargo package (lib + bin) tại `rust/`. Phase này chỉ build các module nền tảng không phụ thuộc GUI: `models`, `secrets`, `storage`, `services::{vdf, search}`, `steam::{schema, job_wait}`, và bin `steam_spike` dùng `steamkit-rs` + protobuf thô. Đây là **Plan 1/4**; roadmap các plan sau ở cuối tài liệu.

**Tech Stack:** Rust 2021 (rustc 1.93), serde/serde_json, thiserror, tokio (current_thread), chacha20poly1305 + getrandom, keyring, base64, unicode-normalization, steamkit-rs 1.0.2 + steamkit-rs-protos 1.0.2 + prost 0.14, qrcode, tempfile (dev).

**Spec:** `docs/superpowers/specs/2026-12-21-rust-port-design.md`

## Global Constraints

- Chỉ dùng Rust crate mới trong `rust/`; không sửa `backend/` hay `src/` cũ; không xoá chúng.
- Không Electron/Tauri/WebKitGTK/browser, không HTTP server nội bộ.
- Không import/migrate dữ liệu từ bản Windows; tên field JSON vẫn camelCase như `backend/Models/ApiContracts.cs`.
- Secret (refresh token, `steamSessionIdCookie`, `steamLoginSecureCookie`, `steamWebApiKey`) không bao ghi plaintext xuống đĩa và không log ra stdout/stderr.
- Mọi file ghi xuống đĩa phải atomic (ghi tmp trong cùng thư mục rồi rename); không để lại file `.tmp-*`.
- Data dir: `$USM_DATA_DIR` nếu set, ngược lại `$XDG_DATA_HOME/ultra-steam-manager`, ngược lại `$HOME/.local/share/ultra-steam-manager`.
- Chạy `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` sạch trước khi coi task xong.
- Commit sau mỗi task. Làm việc trên branch `feat/rust-port` (tạo từ `main` ở Task 1).
- Live test được phép (máy có tài khoản Steam thật + Steam cài sẵn tại `~/.local/share/Steam`); không hardcode credential/token vào source, test, hay commit.
- Mục tiêu RAM là best-effort, parity ưu tiên; phase này không load ảnh/GUI.

## Review Focus

1. **Binary schema/stats file hỏng** (truncated, type byte lạ, rỗng, EOF giữa container) — parser phải trả `Err`, không panic, không loop vô hạn, không cấp phát theo length rác.
2. **Tiếng Việt trong search** (NFD tổ hợp, `Đ`/`đ`, nhiều space, query rỗng) — normalize phải khớp không dấu và không panic; kết quả exact/prefix phải xếp trên fuzzy.
3. **JSON preferences/sessions hỏng hoặc lạ** (truncated, sai kiểu field, field lạ, thiếu field) — load không crash, field lạ bị bỏ qua, account khác không bị mất; fallback default khi file hỏng.
4. **Secret at rest** — file thô `preferences.json`/`sessions.json` không chứa plaintext secret; sai key hoặc ciphertext bị sửa trả lỗi; `secrets.key` mode `0600`; save lỗi không làm mất file cũ (atomic).
5. **Steam response bất thường** — response sai `job_id`/`game_id`, duplicate, hoặc không bao giờ tới: waiter khớp đúng request, bỏ qua stale/duplicate, timeout thay vì treo.

---

### Task 1: Crate scaffold, deps, quality gates

**Files:**
- Create: `.gitignore` (repo root)
- Create: `rust/Cargo.toml`
- Create: `rust/src/lib.rs`
- Create: `rust/src/main.rs`
- Create: `rust/src/services/mod.rs`
- Create: `rust/src/steam/mod.rs`

**Interfaces:**
- Consumes: không.
- Produces: package `ultra-steam-manager` với lib `ultra_steam_manager`; bin `ultra-steam-manager` in `--version`; module tree `models`, `secrets`, `storage`, `services::{vdf, search}`, `steam::{schema, job_wait}` (các file được tạo ở task sau; trong task này chỉ khai báo module nào đã có file để tránh compile lỗi — tạo file rỗng có doc comment cho các module sẽ điền sau).

- [ ] **Step 1: Tạo branch + `.gitignore`**

```bash
git checkout -b feat/rust-port
```
Tạo `.gitignore` ở root với: `/rust/target`, `**/*.rs.bk`, `.DS_Store`, `rust/spike_token*`.

- [ ] **Step 2: Tạo `rust/Cargo.toml`**

```toml
[package]
name = "ultra-steam-manager"
version = "1.2.0"
edition = "2021"
license = "MIT"

[lib]
name = "ultra_steam_manager"
path = "src/lib.rs"

[[bin]]
name = "ultra-steam-manager"
path = "src/main.rs"

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
tokio = { version = "1", features = ["rt", "macros", "sync", "time", "io-util"] }
tokio-util = "0.7"
steamkit-rs = "1.0.2"
steamkit-rs-protos = "1.0.2"
prost = "0.14"
chacha20poly1305 = "0.10"
getrandom = "0.3"
base64 = "0.22"
keyring = { version = "3", features = ["sync-secret-service"] }
dirs = "6"
unicode-normalization = "0.1"
qrcode = { version = "0.14", default-features = false, features = ["unicode"] }

[dev-dependencies]
tempfile = "3"

[profile.release]
opt-level = "s"
lto = "thin"
codegen-units = 1
panic = "abort"
strip = true
```
Nếu `keyring` feature/API khác so với version resolve, đọc `cargo doc`/source của crate đã tải và chỉnh feature cho Secret Service; API vault có thể chứa `keyring` sau `KeyBackend` private.

- [ ] **Step 3: Tạo `src/lib.rs`, `src/main.rs`, module stubs**

`src/lib.rs`:
```rust
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub mod models;
pub mod secrets;
pub mod storage;
pub mod services;
pub mod steam;
```
`src/main.rs`: in `ultra-steam-manager {APP_VERSION}` cho `--version`, còn lại in usage rồi exit 0. Tạo `src/services/mod.rs` (`pub mod vdf; pub mod search;`), `src/steam/mod.rs` (`pub mod schema; pub mod job_wait;`), và các file rỗng tương ứng (`models.rs`, `secrets.rs`, `storage.rs`, `services/vdf.rs`, `services/search.rs`, `steam/schema.rs`, `steam/job_wait.rs`) để `cargo check` xanh.

- [ ] **Step 4: Build + test + lint**

Run:
```bash
cd rust
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo run -- --version
```
Expected: test pass (0 test), clippy/fmt clean, in `ultra-steam-manager 1.2.0`.

- [ ] **Step 5: Commit**

```bash
git add .gitignore rust
git commit -m "chore(rust): scaffold ultra-steam-manager crate"
```

---

### Task 2: Domain models + AppPreferences

**Files:**
- Create/Modify: `rust/src/models.rs`
- Test: inline `#[cfg(test)] mod tests` trong `rust/src/models.rs`

**Interfaces:**
- Consumes: không.
- Produces (tất cả `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`, `#[serde(rename_all = "camelCase")]`, optional field `#[serde(default)]` khi cần):
  - `pub struct AccountProfile { pub key: String, pub mode: String, pub steam_id: String, pub username: String, pub persona_name: String, pub avatar_url: Option<String>, pub persona_state: String, pub custom_status: Option<String> }`
  - `pub struct LocalSteamAccountCandidate { pub steam_id: String, pub account_name: String, pub persona_name: String, pub avatar_url: Option<String>, pub most_recent: bool, pub timestamp: i64 }`
  - `pub struct GameItem { pub app_id: i32, pub name: String, pub playtime_minutes: i32, pub last_played_unix: i64, pub achievements_unlocked: Option<i32>, pub achievements_total: Option<i32>, pub card_drops_remaining: Option<i32>, pub cover_url: Option<String>, pub header_url: Option<String>, pub hero_url: Option<String> }`
  - `pub struct AchievementItem { pub id: String, pub bit_index: i32, pub stat_id: i32, pub name: String, pub description: String, pub icon_unlocked: String, pub icon_locked: String, pub achieved: bool, pub unlock_time_unix: i64, pub global_percent: Option<f64>, pub hidden: bool, pub protected_by_server: bool }`
  - `pub struct StatItem { pub id: String, pub stat_num: i32, pub name: String, pub kind: String, pub value: f64, pub increment_only: bool, pub protected_by_server: bool }`
  - `pub struct GameSamData { pub app_id: i32, pub game_name: String, pub achievements: Vec<AchievementItem>, pub stats: Vec<StatItem>, pub source: String }`
  - `pub struct IdlingStatus { pub active_app_ids: Vec<i32>, pub current_batch_app_ids: Vec<i32>, pub batch_index: i32, pub batch_count: i32, pub next_rotation_at_unix_ms: Option<i64>, pub is_cm_connected: bool, pub started_at_unix_ms: HashMap<i32, i64>, pub auto_idle_app_ids: Vec<i32>, pub auto_idle_enabled: bool }`
  - `pub struct QueuedGameRef { pub app_id: i32, pub name: String }`, `RecentUnlockItem`, `TimedUnlockerState`, `FarmerActiveGame`, `FarmerQueuedGame`, `CardFarmerState`, `FreeSteamDealItem`, `FreeSteamEventsCatalog`, `DiscordRpcStatus`, `EngineBootstrapState`, `QrSessionStartResponse`, `QrSessionStatusDto` — port đủ field/kiểu từ `backend/Models/ApiContracts.cs` (dòng 93–794) và `src/types/api.ts`; field optional dùng `Option<T>`.
  - `pub struct AppPreferences { pub language: String, pub theme: String, pub font: String, pub card_style: String, pub custom_background_data_url: Option<String>, pub disable_tooltips: bool, pub close_to_tray: bool, pub start_minimized: bool, pub anti_away: bool, pub steam_web_api_key: Option<String>, pub steam_session_id_cookie: Option<String>, pub steam_login_secure_cookie: Option<String>, pub discord_rpc_enabled: bool, pub discord_rpc_mode: String, pub discord_rpc_custom_app_id: Option<i32>, pub discord_rpc_custom_state: Option<String>, pub discord_rpc_client_id: Option<String>, pub discord_rpc_show_button: bool, pub ambient_force_motion: bool, pub ambient_intensity: f64, pub ambient_fps: i32, pub ambient_interactive: bool }`
  - `impl Default for AppPreferences` đúng default bản C#: `language="vi-VN"`, `theme="default"`, `font="beVietnamPro"`, `card_style="cover"`, `disable_tooltips=false`, `close_to_tray=true`, `start_minimized=false`, `anti_away=true`, `discord_rpc_enabled=false`, `discord_rpc_mode="auto"`, `discord_rpc_custom_state=Some("Đang chơi trên Steam".into())`, `discord_rpc_show_button=true`, `ambient_force_motion=true`, `ambient_intensity=0.9`, `ambient_fps=30`, `ambient_interactive=true`, các `Option` còn lại `None`.
  - `impl AppPreferences { pub fn apply_patch(&mut self, patch: &serde_json::Value) }` — giống `ApplyJsonPatch` trong `ApiContracts.cs:641-751`: key thiếu → giữ nguyên; sai kiểu → bỏ qua; `language` chỉ nhận `vi-VN`/`en-US`; `cardStyle` chỉ `cover`/`banner`; `discordRpcMode` chỉ `auto`/`custom`; field string optional: trim, rỗng → `None`; `customBackgroundDataUrl`: string → `Some`, kiểu khác → `None`; `ambientIntensity` clamp `0.15..=1.5` (NaN/Inf bỏ qua); `ambientFps` clamp `12..=60` (int hoặc float round); `discordRpcCustomAppId` chỉ int > 0; `ambientForceMotion`/`ambientInteractive`/bool fields chỉ nhận JSON bool.
  - `pub fn normalize_persona_state(input: Option<&str>) -> &'static str` trả một trong `Online, Busy, Away, Snooze, LookingToTrade, LookingToPlay, Invisible` (case-insensitive, mặc định `Online`).
  - `pub const AUTH_MODE_STEAMKIT: &str = "steamkit"; pub const AUTH_MODE_LOCAL: &str = "local";`

- [ ] **Step 1: Viết test fail trước** trong `rust/src/models.rs`

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preferences_defaults_match_contract() {
        let p = AppPreferences::default();
        assert_eq!(p.language, "vi-VN");
        assert_eq!(p.theme, "default");
        assert_eq!(p.font, "beVietnamPro");
        assert_eq!(p.card_style, "cover");
        assert!(p.close_to_tray && p.anti_away && p.ambient_force_motion && p.ambient_interactive);
        assert!(!p.start_minimized && !p.discord_rpc_enabled && !p.disable_tooltips);
        assert_eq!(p.discord_rpc_mode, "auto");
        assert_eq!(p.discord_rpc_custom_state.as_deref(), Some("Đang chơi trên Steam"));
        assert!(p.discord_rpc_show_button);
        assert_eq!(p.ambient_intensity, 0.9);
        assert_eq!(p.ambient_fps, 30);
        assert!(p.steam_web_api_key.is_none());
    }

    #[test]
    fn preferences_patch_validates_and_clamps() {
        let mut p = AppPreferences::default();
        p.apply_patch(&json!({
            "language": "en-US", "theme": "aurora", "font": "inter",
            "cardStyle": "banner", "closeToTray": false, "antiAway": "yes",
            "steamWebApiKey": "  abc  ", "steamSessionIdCookie": "   ",
            "discordRpcEnabled": true, "discordRpcMode": "custom",
            "discordRpcCustomAppId": -5, "discordRpcCustomState": "  hi  ",
            "ambientIntensity": 9.0, "ambientFps": 100.4, "ambientInteractive": false,
            "unknownField": 123
        }));
        assert_eq!(p.language, "en-US");
        assert_eq!(p.theme, "aurora");
        assert_eq!(p.font, "inter");
        assert_eq!(p.card_style, "banner");
        assert!(!p.close_to_tray);
        assert!(p.anti_away); // wrong type ignored
        assert_eq!(p.steam_web_api_key.as_deref(), Some("abc"));
        assert_eq!(p.steam_session_id_cookie, None);
        assert!(p.discord_rpc_enabled);
        assert_eq!(p.discord_rpc_mode, "custom");
        assert_eq!(p.discord_rpc_custom_app_id, None);
        assert_eq!(p.discord_rpc_custom_state.as_deref(), Some("hi"));
        assert_eq!(p.ambient_intensity, 1.5);
        assert_eq!(p.ambient_fps, 60);
        assert!(!p.ambient_interactive);

        p.apply_patch(&json!({"language": "fr-FR", "cardStyle": "weird", "ambientIntensity": 0.01, "ambientFps": 3}));
        assert_eq!(p.language, "en-US");
        assert_eq!(p.card_style, "banner");
        assert_eq!(p.ambient_intensity, 0.15);
        assert_eq!(p.ambient_fps, 12);
    }

    #[test]
    fn dto_field_names_are_camel_case() {
        let item = GameItem {
            app_id: 730, name: "CS2".into(), playtime_minutes: 10, last_played_unix: 99,
            achievements_unlocked: Some(1), achievements_total: Some(2),
            card_drops_remaining: None, cover_url: None, header_url: None, hero_url: None,
        };
        let v = serde_json::to_value(&item).unwrap();
        assert_eq!(v["appId"], 730);
        assert_eq!(v["playtimeMinutes"], 10);
        assert!(v.get("achievementsUnlocked").is_some());
        let ach: AchievementItem = serde_json::from_value(json!({
            "id": "A1", "bitIndex": 3, "statId": 12, "name": "N", "description": "D",
            "iconUnlocked": "u", "iconLocked": "l", "achieved": true, "unlockTimeUnix": 5,
            "hidden": false, "protectedByServer": true
        })).unwrap();
        assert_eq!(ach.bit_index, 3);
        assert!(ach.global_percent.is_none());
        assert!(ach.protected_by_server);
    }

    #[test]
    fn persona_normalization() {
        assert_eq!(normalize_persona_state(None), "Online");
        assert_eq!(normalize_persona_state(Some(" busy ")), "Busy");
        assert_eq!(normalize_persona_state(Some("lookingtoplay")), "LookingToPlay");
        assert_eq!(normalize_persona_state(Some("nope")), "Online");
    }
}
```

- [ ] **Step 2: Chạy test để thấy fail** — `cd rust && cargo test models::` → FAIL (chưa có struct/impl).

- [ ] **Step 3: Implement `models.rs`** — viết structs + serde + defaults + `apply_patch` + `normalize_persona_state`; port nốt các DTO còn lại từ `ApiContracts.cs` (QueuedGameRef, RecentUnlockItem, TimedUnlockerState, FarmerActiveGame, FarmerQueuedGame, CardFarmerState, FreeSteamDealItem, FreeSteamEventsCatalog, DiscordRpcStatus, EngineBootstrapState, QrSessionStartResponse, QrSessionStatusDto, các request payload đơn giản). Dùng `#[serde(default)]` cho field optional để thiếu field khi deserialize không lỗi.

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test models:: && cargo clippy --all-targets -- -D warnings` → PASS.

- [ ] **Step 5: Commit**

```bash
git add rust/src/models.rs
git commit -m "feat(rust): add domain models and preferences patch semantics"
```

---

### Task 3: Secret vault (AEAD + key backend)

**Files:**
- Create/Modify: `rust/src/secrets.rs`
- Test: inline trong `rust/src/secrets.rs`

**Interfaces:**
- Consumes: không.
- Produces:
  - `pub enum VaultError { Io(String), InvalidKey, Crypto, KeyUnavailable(String), InvalidFormat }` (derive `Debug`, `Error`, implement `From<std::io::Error>`).
  - `pub struct SecretVault` (không expose key ra ngoài).
  - `impl SecretVault`:
    - `pub fn from_key(key: [u8; 32]) -> Self`
    - `pub fn open(data_dir: &std::path::Path) -> Result<Self, VaultError>` — nếu env `USM_VAULT_BACKEND=file` thì dùng file; ngược lại thử Secret Service entry `("ultra-steam-manager", "vault-key")`: có password base64 32 byte → dùng; `NoEntry` → sinh key mới, set_password; lỗi khác → fallback file. (Không log key/secret.)
    - `pub fn open_file_backend(data_dir: &std::path::Path) -> Result<Self, VaultError>` — đọc/tạo `<data_dir>/secrets.key` chứa đúng 32 byte raw; khi tạo mới dùng `OpenOptionsExt::mode(0o600)` trên Unix và kiểm tra/từ chối key sai độ dài.
    - `pub fn encrypt(&self, plain: &str) -> Result<String, VaultError>` — nonce 12 byte random (`getrandom::fill`), ChaCha20-Poly1305, output `base64(nonce || ciphertext+tag)` (standard engine, no padding? chọn chuẩn `base64::engine::general_purpose::STANDARD`).
    - `pub fn decrypt(&self, encoded: &str) -> Result<String, VaultError>` — base64 decode → tách nonce (12) → decrypt → UTF-8; lỗi format/tag/key → `Err`, không panic.
  - Prefix `enc:v1:` do `storage` quản lý, vault không thêm prefix.

- [ ] **Step 1: Viết test fail trước**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_decrypt_roundtrip_and_tamper_detection() {
        let vault = SecretVault::from_key([7u8; 32]);
        let enc = vault.encrypt("refresh-token-abc").unwrap();
        assert_ne!(enc, "refresh-token-abc");
        assert!(!enc.contains("refresh"));
        assert_eq!(vault.decrypt(&enc).unwrap(), "refresh-token-abc");
        let other = SecretVault::from_key([8u8; 32]);
        assert!(other.decrypt(&enc).is_err());

        let mut raw = base64::engine::general_purpose::STANDARD.decode(&enc).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        let tampered = base64::engine::general_purpose::STANDARD.encode(raw);
        assert!(vault.decrypt(&tampered).is_err());
        assert!(vault.decrypt("not-base64!!").is_err());
        assert!(vault.decrypt("AAAA").is_err());
    }

    #[test]
    fn file_key_is_reused_and_restricted_to_owner() {
        let dir = tempfile::tempdir().unwrap();
        let vault = SecretVault::open_file_backend(dir.path()).unwrap();
        let enc = vault.encrypt("hello").unwrap();
        let reopened = SecretVault::open_file_backend(dir.path()).unwrap();
        assert_eq!(reopened.decrypt(&enc).unwrap(), "hello");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secrets.key")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn bad_key_file_length_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("secrets.key"), b"short").unwrap();
        assert!(matches!(SecretVault::open_file_backend(dir.path()), Err(VaultError::InvalidKey)));
    }
}
```

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test secrets::` → FAIL.

- [ ] **Step 3: Implement `secrets.rs`** — dùng `chacha20poly1305::{aead::{Aead, KeyInit}, ChaCha20Poly1305, Nonce}`; key backend `keyring::Entry::new(...)` xử lý `keyring::Error::NoEntry` và lỗi platform; thêm dev-dep `base64` đã có trong dependencies.

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test secrets:: && cargo clippy --all-targets -- -D warnings` → PASS.

- [ ] **Step 5: Commit**

```bash
git add rust/src/secrets.rs
git commit -m "feat(rust): add AEAD secret vault with keyring/file key backends"
```

---

### Task 4: Storage (XDG paths, atomic JSON, vault-backed secrets)

**Files:**
- Create/Modify: `rust/src/storage.rs`
- Test: inline trong `rust/src/storage.rs`

**Interfaces:**
- Consumes: `crate::models::*`, `crate::secrets::{SecretVault, VaultError}`.
- Produces:
  - `pub struct StoredAccountRecord { pub key: String, pub mode: String, pub steam_id: String, pub username: String, pub persona_name: String, pub avatar_url: Option<String>, pub persona_state: String, pub custom_status: Option<String>, pub encrypted_refresh_token_base64: Option<String>, pub last_used_unix_ms: i64 }` + `impl StoredAccountRecord { pub fn to_profile(&self) -> AccountProfile }` (persona rỗng → fallback username; persona_state normalize).
  - `pub struct StoredSessionsDocument { pub active_account_key: Option<String>, pub accounts: Vec<StoredAccountRecord> }`
  - `pub struct StoredTimedUnlockerSettings { pub interval_min_sec: i32, pub interval_max_sec: i32, pub idle_while_unlocking: bool, pub skip_hidden: bool, pub queue: Vec<QueuedGameRef> }` (default 30/90/true/false/empty)
  - `pub struct StoredUserListsDocument { pub favorites: Vec<i32>, pub auto_idle_app_ids: Vec<i32>, pub auto_idle_enabled: bool, pub timed_unlocker: StoredTimedUnlockerSettings }`
  - `pub enum StorageError { Io(String), Json(String), Vault(#[from] VaultError) }`
  - `pub struct Storage` (thread-safe: `Mutex` nội bộ)
  - `pub fn default_data_dir() -> PathBuf` (env `USM_DATA_DIR` → `XDG_DATA_HOME` → `$HOME/.local/share`; fallback `./.ultra-steam-manager` nếu không có HOME).
  - `impl Storage`:
    - `pub fn new(root: PathBuf, vault: Arc<SecretVault>) -> Result<Self, StorageError>` — tạo `root` + `root/cache`; load hoặc tạo `preferences.json`, `sessions.json`, `user_lists.json` (JSON camelCase, pretty-print khi ghi); file hỏng → dùng default và ghi lại; field lạ → bỏ qua (serde mặc định). Không ghi đè file hỏng trước khi parse xong (chỉ ghi fresh khi fallback). Secrets đọc/ghi: `steamWebApiKey`, `steamSessionIdCookie`, `steamLoginSecureCookie` trong preferences và `encryptedRefreshTokenBase64` trong sessions lưu dạng `enc:v1:<vault.encrypt(...)>`; khi load, field bắt đầu bằng `enc:v1:` → decrypt; decrypt fail → coi như `None` (không crash). `customBackgroundDataUrl` không mã hoá.
    - `pub fn root_dir(&self) -> &Path`
    - `pub fn get_preferences(&self) -> AppPreferences` (clone plaintext)
    - `pub fn update_preferences(&self, f: impl FnOnce(&mut AppPreferences)) -> Result<AppPreferences, StorageError>` (mutate + save atomic + trả clone)
    - `pub fn saved_account_profiles(&self) -> Vec<AccountProfile>` (sort `last_used_unix_ms` desc)
    - `pub fn active_account_key(&self) -> Option<String>`
    - `pub fn find_record(&self, key: &str) -> Option<StoredAccountRecord>` (so key case-insensitive)
    - `pub fn upsert_account(&self, profile: &AccountProfile, plain_refresh_token: Option<&str>) -> Result<AccountProfile, StorageError>` (set active; encrypt token nếu `Some`; cập nhật last_used; avatar None giữ avatar cũ)
    - `pub fn set_active_account_key(&self, key: Option<&str>) -> Result<(), StorageError>`
    - `pub fn remove_account(&self, key: &str) -> Result<(), StorageError>` (nếu xoá active → active = account có last_used mới nhất còn lại hoặc None)
    - `pub fn decrypt_refresh_token(&self, record: &StoredAccountRecord) -> Option<String>`
    - `pub fn favorites(&self) -> Vec<i32>`, `pub fn toggle_favorite(&self, app_id: i32) -> Result<Vec<i32>, StorageError>` (Append nếu chưa có, remove nếu có)
    - `pub fn auto_idle_config(&self) -> (Vec<i32>, bool)`, `pub fn set_auto_idle_config(&self, app_ids: &[i32], enabled: bool) -> Result<(), StorageError>` (lọc >0, distinct, giữ thứ tự)
    - `pub fn timed_unlocker_settings(&self) -> StoredTimedUnlockerSettings`, `pub fn save_timed_unlocker_settings(&self, settings: &StoredTimedUnlockerSettings) -> Result<(), StorageError>` (clamp min ≥5, max ≥ min)
    - `pub fn load_cached_games(&self, steam_id: &str) -> Option<Vec<GameItem>>`, `pub fn save_cached_games(&self, steam_id: &str, games: &[GameItem]) -> Result<(), StorageError>` (file `cache/games_<ascii-alnum-only steam_id>.json`, compact JSON)
  - Serialization field names của 3 file giống C# (`activeAccountKey`, `encryptedRefreshTokenBase64`, `autoIdleAppIds`, `timedUnlocker`, ...).

- [ ] **Step 1: Viết test fail trước**

```rust
#[cfg(test)]
mod tests {
    use super::*;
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
        }).unwrap();
        let profile = AccountProfile {
            key: "steamkit:76561198000000000".into(), mode: "steamkit".into(),
            steam_id: "76561198000000000".into(), username: "u".into(), persona_name: "P".into(),
            avatar_url: None, persona_state: "Online".into(), custom_status: None,
        };
        s.upsert_account(&profile, Some("REFRESH-SECRET")).unwrap();

        for name in ["preferences.json", "sessions.json"] {
            let raw = std::fs::read_to_string(dir.path().join(name)).unwrap();
            assert!(!raw.contains("SECRET"), "plaintext secret leaked in {name}: {raw}");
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
        assert_eq!(reloaded.decrypt_refresh_token(&rec).as_deref(), Some("REFRESH-SECRET"));
    }

    #[test]
    fn corrupt_files_fall_back_to_defaults_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("preferences.json"), "{broken").unwrap();
        std::fs::write(dir.path().join("user_lists.json"), r#"{"favorites":[1,2,2],"futureField":true}"#).unwrap();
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
            key: key.into(), mode: "steamkit".into(), steam_id: key.into(), username: name.into(),
            persona_name: name.into(), avatar_url: None, persona_state: "Busy".into(), custom_status: None,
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
        settings.queue = vec![QueuedGameRef { app_id: 10, name: "Ten".into() }];
        s.save_timed_unlocker_settings(&settings).unwrap();
        let got = s.timed_unlocker_settings();
        assert_eq!(got.interval_min_sec, 5);
        assert_eq!(got.interval_max_sec, 5);
        assert_eq!(got.queue.len(), 1);

        let games = vec![GameItem {
            app_id: 10, name: "Ten".into(), playtime_minutes: 1, last_played_unix: 0,
            achievements_unlocked: None, achievements_total: None, card_drops_remaining: None,
            cover_url: None, header_url: None, hero_url: None,
        }];
        s.save_cached_games("76561198000/../x", &games).unwrap();
        assert_eq!(s.load_cached_games("76561198000/../x").unwrap(), games);
        assert!(s.root_dir().join("cache/games_76561198000x.json").exists());
    }

    #[test]
    fn data_dir_env_override_is_used() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("USM_DATA_DIR", dir.path());
        assert_eq!(default_data_dir(), dir.path());
        std::env::remove_var("USM_DATA_DIR");
    }
}
```
(Lưu ý: test env chỉ chạy an toàn khi `cargo test -- --test-threads=1` hoặc dùng serial; nếu muốn tránh env toàn cục, đổi test sang kiểm tra `default_data_dir` qua helper nhận env lookup — builder chọn, miễn là không flaky.)

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test storage::` → FAIL.

- [ ] **Step 3: Implement `storage.rs`** — helper `save_atomic(path, bytes)` ghi `path.with_file_name(format!(".{}.{}.tmp", filename, random_hex))` (cùng thư mục), `write_all`, `sync_all` (tùy chọn), rồi `std::fs::rename`; lỗi → xoá tmp và trả `StorageError::Io`. Khi ghi JSON dùng struct trung gian `StoredPreferences` cùng layout với `AppPreferences` nhưng secret field là `Option<String>` đã `enc:v1:`. Tránh deadlock: chỉ giữ mutex khi mutate in-memory + serialize snapshot; không gọi lại method lock khác.

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test storage:: && cargo clippy --all-targets -- -D warnings` → PASS.

- [ ] **Step 5: Commit**

```bash
git add rust/src/storage.rs
git commit -m "feat(rust): add XDG storage with atomic writes and encrypted secrets"
```

---

### Task 5: VDF / ACF text parser

**Files:**
- Create/Modify: `rust/src/services/vdf.rs`
- Test: inline trong `rust/src/services/vdf.rs`

**Interfaces:**
- Consumes: không.
- Produces:
  - `#[derive(Debug, Clone, Default, PartialEq)] pub struct VdfNode { pub value: Option<String>, pub children: Vec<(String, VdfNode)> }` (giữ thứ tự; lookup case-insensitive)
  - `impl VdfNode`:
    - `pub fn get(&self, key: &str) -> Option<&VdfNode>`
    - `pub fn get_string(&self, key: &str) -> Option<&str>`
    - `pub fn get_i64(&self, key: &str, fallback: i64) -> i64`
    - `pub fn get_i32(&self, key: &str, fallback: i32) -> i32`
    - `pub fn get_bool(&self, key: &str, fallback: bool) -> bool` (`"1"` hoặc `true` case-insensitive)
    - `pub fn children(&self) -> &[(String, VdfNode)]`
  - `pub fn parse(text: &str) -> VdfNode`
  - `pub fn parse_file(path: &std::path::Path) -> VdfNode` (thiếu file/lỗi đọc → node rỗng, giống C# `VdfTextParser.ParseFile`)

- [ ] **Step 1: Viết test fail trước**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_vdf_with_escapes_and_comments() {
        let src = r#"
        // comment
        "users"
        {
            "76561198000000000"
            {
                "AccountName"   "player_one"
                "PersonaName"   "Nguyễn \"An\""
                "MostRecent"    "1"
                "Timestamp"     "1700000000"
            }
            "76561198000000001"
            {
                "AccountName" "second"
                "MostRecent" "0"
            }
        }
        "#;
        let root = parse(src);
        let users = root.get("USERS").unwrap();
        assert_eq!(users.children().len(), 2);
        let u = users.get("76561198000000000").unwrap();
        assert_eq!(u.get_string("accountname"), Some("player_one"));
        assert_eq!(u.get_string("PersonaName"), Some("Nguyễn \"An\""));
        assert_eq!(u.get_i64("timestamp", 0), 1700000000);
        assert!(u.get_bool("mostrecent", false));
        assert_eq!(users.get("76561198000000001").unwrap().get_bool("MostRecent", true), false);
    }

    #[test]
    fn handles_unquoted_tokens_and_missing_file() {
        let root = parse("AppState { appid 730 name \"Counter-Strike 2\" }");
        let st = root.get("appstate").unwrap();
        assert_eq!(st.get_i32("appid", 0), 730);
        assert_eq!(st.get_string("name"), Some("Counter-Strike 2"));
        assert_eq!(parse("").children().len(), 0);
        assert_eq!(parse_file(std::path::Path::new("/definitely/missing.vdf")).children().len(), 0);
    }
}
```

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test vdf::` → FAIL.

- [ ] **Step 3: Implement `vdf.rs`** — port `backend/Services/VdfTextParser.cs` 1:1 (tokenizer escape `\n \r \t \" \\`, skip `//` comments, `{`/`}`; key lookup so khớp không phân biệt hoa thường bằng `eq_ignore_ascii_case`; khi gặp key trùng thì thay node cũ như C# `container.Children[key] = ...`, nhưng `get` vẫn tìm key cuối/đầu — thống nhất: thay thế node cũ bằng node mới).

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test vdf:: && cargo clippy --all-targets -- -D warnings` → PASS.

- [ ] **Step 5: Commit**

```bash
git add rust/src/services/vdf.rs
git commit -m "feat(rust): add VDF/ACF text parser"
```

---

### Task 6: Binary KeyValue + SAM schema parser + local user stats reader

**Files:**
- Create/Modify: `rust/src/steam/schema.rs`
- Test: inline trong `rust/src/steam/schema.rs`

**Interfaces:**
- Consumes: `crate::models` (chưa cần ở task này nếu dùng struct schema riêng).
- Produces:
  - `#[derive(Debug, thiserror::Error)] pub enum SchemaError { #[error("unexpected eof")] UnexpectedEof, #[error("invalid binary type {0}")] InvalidType(u8), #[error("invalid utf8")] InvalidUtf8, #[error("io: {0}")] Io(String) }`
  - `#[derive(Debug, Clone, PartialEq)] pub enum VdfValue { String(String), Int32(i32), Float32(f32), UInt64(u64), Int64(i64), Other }`
  - `#[derive(Debug, Clone, Default, PartialEq)] pub struct BinaryKv { pub name: String, pub value: Option<VdfValue>, pub children: Vec<BinaryKv> }`
  - `impl BinaryKv { pub fn get(&self, key: &str) -> Option<&BinaryKv>; pub fn get_str(&self, key: &str) -> Option<&str>; pub fn get_i64(&self, key: &str) -> Option<i64>; }` (lookup case-insensitive)
  - `pub fn read_binary_kv(bytes: &[u8]) -> Result<BinaryKv, SchemaError>`
       Format Valve binary KV quan sát từ file thật (`~/.local/share/Steam/appcache/stats/UserGameStatsSchema_2406770.bin`): entry = 1 byte type + name (cstring UTF-8, NUL-terminated); type `0` = container (theo sau là các entry con tới khi gặp `0x08` End) hoặc empty None nếu không có con (đối xử như container rỗng); type `1`=cstring string; `2`=i32 LE; `3`=f32 LE; `4`=u32 (pointer, bỏ qua → `Other`); `5`=cstring (wide string); `6`=4 byte color (bỏ qua → `Other`); `7`=u64 LE; `8`=End (chỉ hợp lệ khi đóng container; gặp ở root → dừng root); `10`=i64 LE; type khác → `InvalidType`. Trả về virtual root (name rỗng, value None) chứa các entry top-level; EOF ở root là bình thường, EOF giữa entry/container là `UnexpectedEof`. Mọi đọc phải bounds-check trước khi cấp phát/slice (không `Vec::with_capacity` theo length chưa kiểm chứng — cstring không có length prefix).
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum StatKind { Int, Float }` + `impl StatKind { pub fn as_str(self) -> &'static str }` (`"int"`/`"float"`)
  - `#[derive(Debug, Clone, PartialEq)] pub struct AchievementSchemaEntry { pub id: String, pub stat_id: i32, pub bit_index: u8, pub name: String, pub description: String, pub icon_unlocked: String, pub icon_locked: String, pub hidden: bool, pub protected_by_server: bool }`
  - `#[derive(Debug, Clone, PartialEq)] pub struct StatSchemaEntry { pub id: String, pub stat_num: i32, pub name: String, pub kind: StatKind, pub default_value: f64, pub increment_only: bool, pub protected_by_server: bool }`
  - `#[derive(Debug, Clone, Default, PartialEq)] pub struct ParsedSamSchema { pub game_name: String, pub achievements: Vec<AchievementSchemaEntry>, pub stats: Vec<StatSchemaEntry> }`
  - `pub fn parse_schema(bytes: &[u8], app_id: i32, language: &str) -> Result<ParsedSamSchema, SchemaError>` — port `SamSchemaParser.TryParseSchemaStream`: `gamename`; duyệt `stats` children: `stat_id = id` hoặc parse tên; achievement block khi `type` ∈ {"4","ACHIEVEMENTS","ACHIEVEMENT"} hoặc có `bits` con; permission block `& 2` = protected; mỗi bit: bit index từ `bit` hoặc parse tên (0..=31 ngoài range bỏ qua), `name` = id, display `name`/`desc` localized (vi-VN: vietnamese,english,tchinese,schinese; ngôn ngữ khác: english,vietnamese; fallback child đầu non-empty; node leaf dùng value), hidden khi display.hidden hoặc bit.hidden = "1"/"true", icon URL: nếu bắt đầu `http://`/`https://` giữ nguyên, nếu rỗng → `""`, còn lại `https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/{app_id}/{icon.trim_start_matches('/')}`; icon_gray rỗng → dùng icon; stats khi type ∈ {"1","INT","2","FLOAT","3","AVGRATE"} (2/3/FLOAT/AVGRATE = Float), `name` rỗng → `stat_{stat_id}`, default parse f64, incrementonly "1"/"true", protected `permission & 2`. Schema trả về kể cả khi `stats` rỗng (game_name vẫn parse).
  - `pub fn parse_schema_file(path: &std::path::Path, app_id: i32, language: &str) -> Result<ParsedSamSchema, SchemaError>` (không tồn tại → `SchemaError::Io`).
  - `pub fn read_local_user_stats(bytes: &[u8]) -> Result<(std::collections::HashMap<u32, u32>, std::collections::HashMap<(u32, u8), i64>), SchemaError>` — root children hoặc `stats` node children; entry name parse `u32`; `data` node (Int32) → `raw as u32`; `AchievementTimes` children: name parse bit `0..=31` (bỏ qua ngoài range/không parse được), value i64 > 0 → push `((stat_id, bit), ts)`.
  - `pub fn read_local_user_stats_file(path: &std::path::Path) -> Result<..., SchemaError>`.

- [ ] **Step 1: Viết test fail trước** — helper `encode` trong test module dựng binary KV (type 0 container, 1 string, 2 i32, 3 f32, 8 end), fixture schema gồm: stat 11 INT "Score" (display name localized `vietnamese`/`english`, default "5", incrementonly "1"), stat 12 ACHIEVEMENTS có `bits` gồm bit 0 (`name="ACH_ONE"`, display name/desc english+vietnamese, hidden "1", icon "abc.jpg", icon_gray "abc_g.jpg", permission 2) và bit 1 (`name="ACH_TWO"`, type cũng có thể đặt `type=4` trên block; không protected, hidden 0). Thêm test với bytes thật nếu file tồn tại:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Vec<u8> { let mut b = v.as_bytes().to_vec(); b.push(0); b }
    fn entry_str(name: &str, val: &str) -> Vec<u8> { let mut b = vec![1]; b.extend(s(name)); b.extend(s(val)); b }
    fn entry_i32(name: &str, val: i32) -> Vec<u8> { let mut b = vec![2]; b.extend(s(name)); b.extend(val.to_le_bytes()); b }
    fn container(name: &str, children: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0]; b.extend(s(name));
        for c in children { b.extend(c); }
        b.push(8); b
    }
    fn root(children: &[Vec<u8>]) -> Vec<u8> { let mut b = vec![]; for c in children { b.extend(c); } b.push(8); b }

    fn fixture_schema() -> Vec<u8> {
        let ach_block = container("12", &[
            entry_str("type", "ACHIEVEMENTS"),
            container("bits", &[
                container("0", &[
                    entry_str("name", "ACH_ONE"),
                    container("display", &[
                        container("name", &[entry_str("english", "First"), entry_str("vietnamese", "Đầu tiên")]),
                        container("desc", &[entry_str("english", "Desc one")]),
                        entry_str("hidden", "1"),
                        entry_str("icon", "abc.jpg"),
                        entry_str("icon_gray", "abc_g.jpg"),
                    ]),
                    entry_i32("permission", 2),
                ]),
                container("1", &[
                    entry_str("name", "ACH_TWO"),
                    container("display", &[
                        container("name", &[entry_str("english", "Second")]),
                        entry_str("hidden", "0"),
                        entry_str("icon", "two.jpg"),
                    ]),
                ]),
            ]),
        ]);
        let stat_block = container("11", &[
            entry_str("type", "INT"),
            entry_str("name", "Score"),
            container("display", &[container("name", &[entry_str("vietnamese", "Điểm"), entry_str("english", "Score")])]),
            entry_str("default", "5"),
            entry_str("incrementonly", "1"),
        ]);
        root(&[container("2406770", &[
            container("stats", &[stat_block, ach_block]),
            entry_i32("version", 11),
            entry_str("gamename", "Test Game"),
        ])])
    }

    #[test]
    fn parses_schema_and_localizes() {
        let bytes = fixture_schema();
        let vi = parse_schema(&bytes, 2406770, "vi-VN").unwrap();
        assert_eq!(vi.game_name, "Test Game");
        assert_eq!(vi.achievements.len(), 2);
        let a = &vi.achievements[0];
        assert_eq!(a.id, "ACH_ONE");
        assert_eq!(a.stat_id, 12);
        assert_eq!(a.bit_index, 0);
        assert_eq!(a.name, "Đầu tiên");
        assert_eq!(a.description, "Desc one");
        assert!(a.hidden && a.protected_by_server);
        assert_eq!(a.icon_unlocked, "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/2406770/abc.jpg");
        assert_eq!(a.icon_locked, "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/2406770/abc_g.jpg");
        let b = &vi.achievements[1];
        assert!(!b.protected_by_server);
        assert_eq!(b.icon_unlocked, "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/2406770/two.jpg");
        assert_eq!(b.icon_locked, b.icon_unlocked);
        let en = parse_schema(&bytes, 2406770, "en-US").unwrap();
        assert_eq!(en.achievements[0].name, "First");
        assert_eq!(vi.stats[0].id, "Score");
        assert_eq!(vi.stats[0].stat_num, 11);
        assert_eq!(vi.stats[0].kind, StatKind::Int);
        assert_eq!(vi.stats[0].default_value, 5.0);
        assert_eq!(vi.stats[0].name, "Điểm");
        assert!(vi.stats[0].increment_only && !vi.stats[0].protected_by_server);
    }

    #[test]
    fn malformed_binary_returns_err_not_panic() {
        assert!(matches!(read_binary_kv(&[]), Err(SchemaError::UnexpectedEof)));
        assert!(matches!(read_binary_kv(&[1, b'a', 0]), Err(SchemaError::UnexpectedEof)));
        assert!(matches!(read_binary_kv(&[2, b'a', 0, 1, 2]), Err(SchemaError::UnexpectedEof)));
        assert!(matches!(read_binary_kv(&[99, b'a', 0]), Err(SchemaError::InvalidType(99))));
        assert!(matches!(read_binary_kv(&[0, b'x', 0]), Err(SchemaError::UnexpectedEof)));
        assert!(matches!(read_binary_kv(&[1, 0xff, 0xfe, 0]), Err(SchemaError::InvalidUtf8)));
        for len in 0..24 {
            let mut f = fixture_schema();
            f.truncate(len);
            let _ = parse_schema(&f, 1, "vi-VN"); // must not panic
        }
    }

    #[test]
    fn reads_local_user_stats() {
        let bytes = root(&[container("stats", &[
            container("12", &[
                entry_i32("data", 0b11),
                container("AchievementTimes", &[
                    entry_i32("0", 1700000000), // encoding int32 for test; real file may use i64 type 10
                ]),
            ]),
        ])]);
        let (vals, times) = read_local_user_stats(&bytes).unwrap();
        assert_eq!(vals.get(&12), Some(&3));
        assert_eq!(times.get(&(12, 0)), Some(&1700000000));
    }

    #[test]
    fn parses_real_local_schema_when_present() {
        let path = std::path::Path::new("/home/h4x0rc/.local/share/Steam/appcache/stats/UserGameStatsSchema_2406770.bin");
        if !path.exists() { return; }
        let schema = parse_schema_file(path, 2406770, "en-US").unwrap();
        assert_eq!(schema.achievements.len(), 1);
        assert_eq!(schema.achievements[0].id, "NEW_ACHIEVEMENT_12_0_NAME");
        assert_eq!(schema.achievements[0].name, "Bodycam Zombie");
    }
}
```

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test steam::schema::` → FAIL.

- [ ] **Step 3: Implement `schema.rs`** — đọc bytes bằng cursor (`std::io::Cursor`), helper `read_cstring` (tìm NUL trong slice, `from_utf8`, trả `UnexpectedEof`/`InvalidUtf8`), helper parse container đệ quy (có giới hạn depth hợp lý vd 64 để chống input lồng sâu → `SchemaError::UnexpectedEof`/InvalidType; không panic). Tham chiếu C# ở `backend/Services/SamSchemaParser.cs` cho các quy tắc localized/type/permission. Ghi chú: `AchievementTimes` trong file thật có thể là Int32 hoặc Int64; `get_i64` phải nhận cả `VdfValue::Int32(v) => Some(v as i64)`, `Int64`, `UInt64` (cast an toàn) để test fixture và file thật đều qua.

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test steam::schema:: && cargo clippy --all-targets -- -D warnings` → PASS (bao gồm test file thật vì máy đang có `UserGameStatsSchema_2406770.bin`).

- [ ] **Step 5: Commit**

```bash
git add rust/src/steam/schema.rs
git commit -m "feat(rust): add binary KeyValue reader and SAM schema parser"
```

---

### Task 7: Search (Vietnamese normalization + ranked matching)

**Files:**
- Create/Modify: `rust/src/services/search.rs`
- Test: inline trong `rust/src/services/search.rs`

**Interfaces:**
- Consumes: `crate::models::{GameItem, AchievementItem}`.
- Produces:
  - `pub fn normalize_vietnamese(input: &str) -> String` — NFKD (`unicode_normalization::UnicodeNormalization::nfkd`), bỏ kí tự có `is_combining_mark()`, `đ`/`Đ` → `d`, lowercase, gộp whitespace thành 1 space, trim.
  - `pub fn levenshtein(a: &str, b: &str) -> usize` (thuật toán DP 2 hàng, tính theo `char`).
  - Hằng số tier: `pub const SCORE_APP_ID: i32 = 0; SCORE_EXACT: i32 = 10; SCORE_PREFIX: i32 = 20; SCORE_WORD_PREFIX: i32 = 30; SCORE_ACRONYM: i32 = 40; SCORE_SUBSTRING: i32 = 50; SCORE_TYPO: i32 = 60;`
  - `pub fn score_game(query: &str, name: &str, app_id: i32) -> Option<i32>` — query sau normalize:
    - rỗng → `Some(SCORE_TYPO)` (UI treat như no filter; filter_games trả nguyên danh sách)
    - query toàn số và `parse::<i32>() == Ok(app_id)` → `SCORE_APP_ID`
    - name normalized exact → 10; starts_with → 20; mọi từ query là prefix của một từ trong name → 30; acronym (chữ đầu các từ name, nối liền) starts_with query_nospace → 40; name.contains(query) → 50; typo: với query.len() >= 4, nếu có từ name hoặc cả name có levenshtein ≤ 1 (len < 8) hoặc ≤ 2 (len ≥ 8) → 60; còn lại None.
  - `pub fn filter_games<'a>(query: &str, games: &'a [GameItem]) -> Vec<&'a GameItem>` — query normalize rỗng → trả tất cả theo thứ tự gốc; ngược lại sort theo `(score, name.to_lowercase())` tăng dần.
  - `pub fn score_achievement(query: &str, id: &str, name: &str, description: &str) -> Option<i32>` — id exact → 0; name exact → 10; name prefix → 20; word prefix → 30; description contains → 40; name/description substring → 50; id substring → 55; query rỗng → Some(60).
  - `pub fn filter_achievements<'a>(query: &str, items: &'a [AchievementItem]) -> Vec<&'a AchievementItem>` (sort score tăng dần, ổn định theo thứ tự gốc khi bằng).

- [ ] **Step 1: Viết test fail trước**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AchievementItem, GameItem};

    fn game(app_id: i32, name: &str) -> GameItem {
        GameItem { app_id, name: name.into(), playtime_minutes: 0, last_played_unix: 0,
            achievements_unlocked: None, achievements_total: None, card_drops_remaining: None,
            cover_url: None, header_url: None, hero_url: None }
    }
    fn ach(id: &str, name: &str, desc: &str) -> AchievementItem {
        AchievementItem { id: id.into(), bit_index: 0, stat_id: 0, name: name.into(), description: desc.into(),
            icon_unlocked: String::new(), icon_locked: String::new(), achieved: false, unlock_time_unix: 0,
            global_percent: None, hidden: false, protected_by_server: false }
    }

    #[test]
    fn normalizes_vietnamese_diacritics_and_case() {
        assert_eq!(normalize_vietnamese("  Sơn Mài Hoàng Kim  "), "son mai hoang kim");
        assert_eq!(normalize_vietnamese("ĐƯỜNG"), "duong");
        let nfd = "So\u{031b}n Ma\u{0300}i"; // decomposed forms
        assert_eq!(normalize_vietnamese(nfd), "son mai");
    }

    #[test]
    fn ranks_exact_and_prefix_before_typos() {
        let games = vec![
            game(730, "Counter-Strike 2"),
            game(10, "Cyberpunk 2077"),
            game(20, "Cyber Chase"),
            game(30, "Grand Theft Auto V"),
        ];
        let r = filter_games("cyber", &games);
        let names: Vec<_> = r.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["Cyber Chase", "Cyberpunk 2077"]);
        let r = filter_games("gta", &games);
        assert_eq!(r[0].app_id, 30);
        let r = filter_games("730", &games);
        assert_eq!(r[0].app_id, 730);
        let r = filter_games("cybeprunk", &games); // typo
        assert_eq!(r[0].name, "Cyberpunk 2077");
        assert_eq!(filter_games("", &games).len(), 4);
        assert!(filter_games("zzzzzz", &games).is_empty());
    }

    #[test]
    fn achievement_search_matches_name_desc_id() {
        let items = vec![
            ach("ACH_ONE", "First Steps", "Finish the tutorial"),
            ach("ACH_TWO", "Tutorial Master", "Complete all lessons"),
        ];
        let r = filter_achievements("tutorial", &items);
        assert_eq!(r.len(), 2);
        let r = filter_achievements("ACH_ONE", &items);
        assert_eq!(r[0].id, "ACH_ONE");
        let r = filter_achievements("lessons", &items);
        assert_eq!(r[0].id, "ACH_TWO");
        assert_eq!(filter_achievements("", &items).len(), 2);
    }
}
```

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test services::search::` → FAIL.

- [ ] **Step 3: Implement `search.rs`** — dùng `unicode_normalization::char::is_combining_mark`; cẩn thận `to_lowercase()` có thể sinh nhiều char, xử lý theo `String`; Levenshtein theo `Vec<char>`, tối ưu trả sớm nếu `|len_a - len_b| > max_dist`. Không cache toàn cục ở phase này (giữ đơn giản, không rò RAM).

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test services::search:: && cargo clippy --all-targets -- -D warnings` → PASS.

- [ ] **Step 5: Commit**

```bash
git add rust/src/services/search.rs
git commit -m "feat(rust): add Vietnamese-diacritic-insensitive ranked search"
```

---

### Task 8: Job waiter cho raw Steam responses

**Files:**
- Create/Modify: `rust/src/steam/job_wait.rs`
- Test: inline trong `rust/src/steam/job_wait.rs`

**Interfaces:**
- Consumes: `tokio::sync::oneshot`, `tokio::time::timeout`.
- Produces:
  - `pub struct JobWaiter<T> { /* Mutex<HashMap<u64, Pending<T>>> */ }` với:
    - `pub fn new() -> Self`
    - `pub fn register(&self, job_id: u64, game_id: Option<u64>) -> tokio::sync::oneshot::Receiver<T>` — nếu job_id đã tồn tại, thay entry cũ (drop sender cũ → receiver cũ resolved Err/cancelled).
    - `pub fn cancel(&self, job_id: u64)`
    - `pub fn complete(&self, job_id: u64, game_id: Option<u64>, value: T) -> bool` — tìm theo `job_id` trước; nếu không có và `game_id` Some, tìm entry có `game_id` khớp; nếu vẫn không có và đúng 1 entry đang chờ thì nhận entry đó (giống fallback C# `SamUserStatsMsgHandler`); remove entry rồi `send(value)`. Không tìm thấy → `false` (stale/duplicate response bị bỏ qua).
    - `pub async fn wait_with_timeout(rx: oneshot::Receiver<T>, timeout: std::time::Duration) -> Option<T>` — `tokio::time::timeout(timeout, rx).await.ok().and_then(|r| r.ok())`.
    - `pub fn pending_len(&self) -> usize`

- [ ] **Step 1: Viết test fail trước**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn resolves_by_job_id_and_supports_out_of_order() {
        let w = JobWaiter::<&'static str>::new();
        let rx1 = w.register(1, Some(100));
        let rx2 = w.register(2, Some(200));
        assert!(w.complete(2, Some(200), "two"));
        assert!(w.complete(1, Some(100), "one"));
        assert_eq!(JobWaiter::wait_with_timeout(rx1, Duration::from_millis(50)).await, Some("one"));
        assert_eq!(JobWaiter::wait_with_timeout(rx2, Duration::from_millis(50)).await, Some("two"));
        assert_eq!(w.pending_len(), 0);
    }

    #[tokio::test]
    async fn stale_and_duplicate_responses_are_ignored() {
        let w = JobWaiter::<u32>::new();
        let _a = w.register(7, Some(70));
        let _b = w.register(8, Some(80));
        assert!(!w.complete(999, Some(999), 1)); // >1 pending, no match -> ignored
        assert!(w.complete(8, Some(80), 42));
        assert!(!w.complete(8, Some(80), 43)); // duplicate rejected
        assert_eq!(w.pending_len(), 1);
    }

    #[tokio::test]
    async fn single_pending_fallback_matches_csharp_behaviour() {
        let w = JobWaiter::<u32>::new();
        let rx = w.register(5, Some(50));
        assert!(w.complete(999, Some(999), 77)); // exactly one pending -> fallback
        assert_eq!(JobWaiter::wait_with_timeout(rx, Duration::from_millis(50)).await, Some(77));
    }

    #[tokio::test]
    async fn matches_by_game_id_when_job_id_mismatched() {
        let w = JobWaiter::<&'static str>::new();
        let _a = w.register(1, Some(100));
        let rx_b = w.register(2, Some(200));
        assert!(w.complete(777, Some(200), "by-game"));
        assert_eq!(JobWaiter::wait_with_timeout(rx_b, Duration::from_millis(50)).await, Some("by-game"));
        assert_eq!(w.pending_len(), 1);
    }

    #[tokio::test]
    async fn times_out_without_response_and_cancel_removes_pending() {
        let w = JobWaiter::<u32>::new();
        let rx = w.register(1, Some(10));
        assert_eq!(JobWaiter::wait_with_timeout(rx, Duration::from_millis(20)).await, None);
        let _rx2 = w.register(2, Some(20));
        w.cancel(2);
        assert_eq!(w.pending_len(), 1); // entry 1 still pending after timeout (caller must cancel; contract: timeout sender dropped only when rx dropped)
        w.cancel(1);
        assert_eq!(w.pending_len(), 0);
    }
}
```

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test steam::job_wait::` → FAIL.

- [ ] **Step 3: Implement `job_wait.rs`** — `std::sync::Mutex<HashMap<u64, Pending<T>>>`; cẩn thận không giữ lock khi `send` (lấy entry ra rồi drop guard). `wait_with_timeout` generic không ràng buộc `T: Send` thừa.

- [ ] **Step 4: Chạy test + clippy** — `cd rust && cargo test steam::job_wait:: && cargo clippy --all-targets -- -D warnings` → PASS.

- [ ] **Step 5: Commit**

```bash
git add rust/src/steam/job_wait.rs
git commit -m "feat(rust): add job waiter for raw Steam CM responses"
```

---

### Task 9: `steam_spike` CLI — live anonymous + QR login + raw ClientGetUserStats

**Files:**
- Create: `rust/src/bin/steam_spike.rs`
- Create/Modify: `rust/README.md` (hướng dẫn build + chạy spike)
- Test: unit test cho `parse_cli_args` trong `steam_spike.rs`; live test là manual verification.

**Interfaces:**
- Consumes: `steamkit`, `steamkit_protos`, `crate::steam::job_wait::JobWaiter`, `qrcode`, `tokio_util::sync::CancellationToken`.
- Produces:
  - CLI: `steam_spike anon` | `steam_spike qr [--app-id <N>]`.
  - `fn parse_cli_args(args: &[String]) -> Result<SpikeCommand, String>` với `enum SpikeCommand { Anon, Qr { app_id: Option<u32> } }` (sai arg → Err message).
  - `struct StatsProbe { pub schema_len: usize, pub stat_count: usize, pub achievement_block_count: usize }`.
  - `async fn probe_raw_stats(client: &std::sync::Arc<SteamClient>, steam_id: u64, app_id: u32) -> Result<StatsProbe, String>`:
    - tạo `JobWaiter<CMsgClientGetUserStatsResponse>`, đăng ký qua custom `ClientMsgHandler` (`ProbeHandler`) được `client.add_handler(...)`; handler chỉ quan tâm `EMsg::ClientGetUserStatsResponse`: parse `ClientMsgProtobuf::<CMsgClientGetUserStatsResponse>::from_packet(packet_msg)`, lấy target job id từ header (proto header `target_job_id`), gọi `waiter.complete(job_id, Some(body.game_id), body)` bỏ qua lỗi parse.
    - job_id = `client.get_next_job_id().value()`; `let mut msg = ClientMsgProtobuf::<CMsgClientGetUserStats>::new(EMsg::ClientGetUserStats); msg.set_source_job_id(job_id.into());` set body fields: `game_id = app_game_id(app_id)` (dùng `steamkit::types::game_id::GameID` để encode giống `new GameID((uint)appId).ToUInt64()`), `schema_local_version = -1`, `crc_stats = 0`, `steam_id_for_user = steam_id`; `client.send(&msg)`; chờ `JobWaiter::wait_with_timeout(rx, Duration::from_secs(8))`; timeout → `Err("timeout waiting for ClientGetUserStatsResponse")`; `eresult != EResult::OK` → `Err(format!("eresult {:?}", body.eresult))`; còn lại trả `StatsProbe { schema_len: body.schema.len(), stat_count: body.stats.len(), achievement_block_count: body.achievement_blocks.len() }`.
    - Xoá handler khỏi client sau khi xong (nếu API `remove_handler` yêu cầu Arc) để không leak.
  - `async fn run_anon() -> Result<(), String>`: `SteamClient::new()`, subscribe `ConnectedCallback` → `steam_user.log_on_anonymous()`, subscribe `LoggedOnCallback` → gửi kết quả qua `tokio::sync::oneshot`, spawn pump task gọi `client.run_wait_callbacks_timeout(Duration::from_millis(200)).await` liên tục (AbortOnDrop / handle abort cuối hàm), `client.connect(None)`, chờ logged-on tối đa 20s; `EResult::OK` → Ok; disconnect; in `anon logon OK`.
  - `async fn run_qr(app_id: Option<u32>) -> Result<(), String>`:
    - `SteamClient::new()`, connect, chờ `ConnectedCallback` tối đa 12s (dùng oneshot + pump).
    - `AuthSessionDetails { device_friendly_name: Some("Ultra Steam Manager".into()), is_persistent_session: true, website_id: Some("Client".into()), ..AuthSessionDetails::new() }`.
    - `let qr = client.authentication().begin_auth_session_via_qr(&details).await.map_err(...)?;`
    - In `QR URL: {challenge_url}`; render QR ra terminal bằng `qrcode::QrCode::new(url.as_bytes())` + `render::<qrcode::render::unicode::Dense1x2>().dark_color(...).light_color(...).build()` (nếu render lỗi chỉ in URL).
    - `let cancel = CancellationToken::new();` timeout 3 phút (`tokio::select!` giữa `qr.polling_wait_for_result(cancel.clone())` và sleep 180s → cancel + Err). Kết quả `AuthPollResult { account_name, refresh_token, .. }`.
    - Logon: subscribe `LoggedOnCallback`; `steam_user.log_on(&LogOnDetails { username: Some(account_name.clone()), access_token: Some(refresh_token.clone()), should_remember_password: true, ..Default::default() })`; chờ tối đa 20s; lấy steam_id từ `logged_on.client_steam_id` (hoặc `steam_user.steam_id()`), in `steam_id=...` (KHÔNG in token/refresh_token).
    - Nếu `Some(app_id)`: gọi `probe_raw_stats(&client, steam_id_u64, app_id).await?` và in `schema_len=... stats=... ach_blocks=...`.
    - Disconnect + dừng pump; không ghi token xuống disk.
  - `src/main.rs` giữ nguyên; bin auto-discovered từ `src/bin/steam_spike.rs`.

- [ ] **Step 1: Viết unit test fail cho CLI args** trong `steam_spike.rs`

```rust
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_cli_commands() {
        assert_eq!(parse_cli_args(&["anon".into()]).unwrap(), SpikeCommand::Anon);
        assert_eq!(parse_cli_args(&["qr".into()]).unwrap(), SpikeCommand::Qr { app_id: None });
        assert_eq!(parse_cli_args(&["qr".into(), "--app-id".into(), "730".into()]).unwrap(), SpikeCommand::Qr { app_id: Some(730) });
        assert!(parse_cli_args(&[]).is_err());
        assert!(parse_cli_args(&["qr".into(), "--app-id".into(), "abc".into()]).is_err());
        assert!(parse_cli_args(&["nope".into()]).is_err());
    }
}
```
(`SpikeCommand` cần `Debug, PartialEq, Eq`.)

- [ ] **Step 2: Chạy test fail** — `cd rust && cargo test --bin steam_spike` → FAIL.

- [ ] **Step 3: Implement `steam_spike.rs`** — đọc API thật trong `~/.cargo/registry/src/*/steamkit-rs-1.0.2/` khi tên method/field khác (vd cách lấy `target_job_id` từ `ClientMsgProtobuf`, `GameID` constructor, `EResult` path `steamkit_protos::steam::EResult` hay `steamkit::base::...`); ưu tiên compile được hơn là đoán. Pump callback phải chạy đồng thời mọi lúc chờ auth/logon (spawn task riêng dùng `Arc<SteamClient>` clone). Khi `polling_wait_for_result` gọi `accept_device_confirmation`/Guard, QR flow không cần authenticator.

- [ ] **Step 4: Build + unit test + lint**

```bash
cd rust
cargo test --bin steam_spike
cargo clippy --all-targets -- -D warnings
cargo build --bin steam_spike
```
Expected: PASS.

- [ ] **Step 5: Live smoke — anonymous**

```bash
cd rust && timeout 40 cargo run --bin steam_spike -- anon
```
Expected: exit 0, in `anon logon OK` (hoặc lỗi mạng rõ ràng nếu offline; không treo).

- [ ] **Step 6: Live smoke — QR + raw GetUserStats**

Chạy với một AppID bạn sở hữu (ví dụ game có achievements; cần Steam Mobile để quét):
```bash
cd rust && timeout 240 cargo run --bin steam_spike -- qr --app-id <OWNED_APPID>
```
Expected: in QR URL + QR terminal; user quét & approve trên Steam Mobile; in `steam_id=...`; sau đó in `schema_len=<n> stats=<n> ach_blocks=<n>` (schema_len > 0, ach_blocks ≥ 1 với game có achievement). Nếu response lỗi (vd `EResult::Fail` do chưa own game), ghi lại kết quả thực tế và thử game khác — không che giấu lỗi. Không paste token vào output/log.

- [ ] **Step 7: Viết `rust/README.md`** ngắn gọn: yêu cầu hệ thống (Ubuntu, cargo), lệnh build/test/clippy, cách chạy `anon`/`qr`, ghi chú không commit token, ghi chú Plan 1 scope.

- [ ] **Step 8: Commit**

```bash
git add rust/src/bin/steam_spike.rs rust/README.md
git commit -m "feat(rust): add Steam protocol spike CLI (anon, QR login, raw user stats)"
```

---

## Self-Review

- **Spec coverage (phase 1 phần của spec):** scaffolding + crate layout (§5.1, §5.2 runtime chưa cần), models/preferences (§5.4, §5.7 preferences), secrets (§5.4), storage XDG/atomic/cache (§5.4), VDF (§5.6 LocalSteam), binary KV + SAM schema + local user stats (§5.5 SAM), search tiếng Việt (§5.6), job waiter cho raw response (§5.5 SAM), SteamKit spike + live verification (§5.5, §8 rủi ro steamkit-rs). Các phần còn lại (Steam engine đầy đủ, artwork, free games, discord, automation, egui UI, tổng hợp parity, đo RAM) thuộc Plan 2–4.
- **Type consistency:** `JobWaiter<T>::register/complete/wait_with_timeout/cancel`, `SecretVault::{from_key, open_file_backend, encrypt, decrypt}`, `Storage::new(root, vault)` được dùng đúng giữa các task; `AppPreferences` field names thống nhất ở models/storage.
- **Test for Review Focus:** (1) Task 6 malformed + fuzz-truncate; (2) Task 7 Vietnamese NFD/Đ/ordering; (3) Task 4 corrupt/unknown JSON; (4) Task 3 tamper/key perm + Task 4 plaintext scan/leftover tmp; (5) Task 8 stale/duplicate/match-by-game/timeout.
- **Proportion:** plan giữ ở mức interface + test assertions + quy tắc cụ thể, không chép body implementation.

## Roadmap các plan tiếp theo

- **Plan 2 — Steam core engine (headless):** `SteamEngine` session/QR/credentials+Guard/local-select/switch/logout/reconnect/anti-away; idling 32-slot rotation + heartbeat + kick session + free license; SAM get/update stats (dùng `schema.rs` + `job_wait.rs`), library merge, local Steam Linux paths, Web API/Community XML clients, artwork resolver, free games service, Discord RPC Unix socket, automation (timed unlocker + card farmer). Kết thúc bằng headless test + live E2E service-level.
- **Plan 3 — egui UI:** app shell/titlebar/sidebar/tray, theme tokens + 18 presets + ambient canvas CPU + fonts, i18n vi/en, tất cả views (SignIn, Library, Favorites, Idling, SAM, Timed Unlocker, Card Farmer, Auto-Idle, Free Games, Settings) + global search + toasts/modals; nối vào Core actor (`Command`/`Event`).
- **Plan 4 — Polish & release:** parity audit từng label/hành vi theo `src/i18n/*.ts` và `src/components/`, xử lý edge cases, đo RSS theo kịch bản spec §6, tối ưu RAM/texture cache, README-vi build/run/checklist, license/attribution.