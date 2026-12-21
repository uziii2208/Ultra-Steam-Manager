# Ultra Steam Manager — Rust Port cho Ubuntu (RAM tối thiểu) — Design

Ngày: 2026-12-21
Trạng thái: Đã bổ sung theo builder check — chờ duyệt

## 1. Mục tiêu & lý do

Port toàn bộ Ultra Steam Manager (hiện là Windows-only: Next.js/React UI + .NET 10
Kestrel backend + WinForms/WebView2 shell + SteamKit2) sang **Rust**, chạy native trên
**Ubuntu desktop** (X11/Wayland), giữ **đầy đủ tính năng** như bản gốc, với **mức RAM
thấp nhất có thể** — mục tiêu idle trong tray **< 40 MB RSS**, cửa sổ mở ~50–70 MB.

Người dùng đã chốt:
- Phạm vi: **đầy đủ tính năng + GUI desktop**.
- UI: **GUI native Rust dùng egui/eframe**.
- Kiến trúc: **một binary nguyên khối** (egui + tokio + steamkit-rs), bỏ hẳn
  Next.js, REST API và WebView.
- Protocol Steam: dùng crate **`steamkit-rs` 1.0.2** (port của SteamKit2 4.0.0-Beta.1),
  bổ sung các phần thiếu bằng raw message/protobuf, không tự viết lại CM protocol.

## 2. Goals / Non-goals / Anti-goals

### Goals
- Parity tính năng theo backend C# + UI React hiện có:
  - Đăng nhập Steam: QR, username/password + Steam Guard (device code, email code,
    device confirm), Local Steam Client attach, lưu/switch/xoá nhiều tài khoản,
    auto-resume phiên đã lưu, persona state + custom status, reconnect backoff.
  - Idling đa game không giới hạn với smart 32-slot batch rotation (pinned overlay
    từ unlocker/farmer + manual list), heartbeat, xử lý PlayingSessionBlocked,
    auto-claim free license cho batch.
  - SAM: đọc/ghi achievements & stats qua `ClientGetUserStats` /
    `ClientStoreUserStats2` (xử lý `crc_stats`, retry khi `stats_out_of_date`,
    server-protected bits, unlock timestamps, int/float stats), parse schema
    binary `UserGameStatsSchema_<appId>.bin`, đọc local `UserGameStats_<acc>_<app>.bin`,
    fallback Steam Web API, cache schema.
  - Thư viện game: merge nhiều nguồn (CM Unified `Player.GetOwnedGames`, Web API,
    Community XML, local ACF, PICS license → product info, local achievement counts),
    cache memory + disk, artwork 4 tầng (PICS, StoreBrowseService, local
    `appcache/librarycache`, CDN HEAD + test-server inheritance), favorites, search
    tiếng Việt không dấu + acronym + typo-tolerant.
  - Free Games Radar (-100% giveaways + trending free) và claim license trực tiếp.
  - Timed Achievement Unlocker (queue, interval random, skip hidden, idle đồng thời,
    recent unlocks, persist cấu hình).
  - Card Farmer (scrape Steam Community badges bằng cookie, partition active/queued,
    recheck 5 phút, reconcile drops, completed games).
  - Discord Rich Presence (IPC, detectable catalog mapping, custom/pin game, 3-tier
    payload fallback, button "View on Steam", refresh 25s, status).
  - Settings đầy đủ: General (language vi-VN/en-US, card style, anti-away, close to
    tray, start minimized, tooltips), Appearance (18 theme presets, 10 animated
    ambient themes mô phỏng bằng CPU, intensity, FPS 24/30/60, mouse parallax,
    9 font families có dấu tiếng Việt, custom background image), Discord, Steam API
    & Cookie, FAQ, About.
  - Shell: titlebar tuỳ biến (drag/min/max/close), sidebar collapsible + quick search
    (Ctrl+K) + Stop All Idling, toasts, confirm modals, tooltips, tray icon /
    close-to-tray / start-minimized.
- Mức RAM: idle tray < 40 MB RSS; có cửa sổ ~50–70 MB là **mục tiêu phấn đấu, không
  phải gate cứng** — parity tính năng/hiệu ứng được ưu tiên nếu xung đột; luôn báo
  số đo RSS thực tế và ghi lại trong README. Đo bằng release build trên máy Ubuntu
  hiện tại (X11 hoặc Wayland của phiên thực tế), RSS của main process từ
  `/proc/self/status` (`VmRSS`), không cộng RSS các tiến trình Steam/Discord bên ngoài.
- Chạy trên Ubuntu desktop (X11 & Wayland); build từ source bằng
  `cargo build --release` trên chính máy đích (không yêu cầu một binary chạy chung
  nhiều phiên bản Ubuntu/glibc).

### Non-goals
- Không hỗ trợ Windows/macOS.
- Không giữ REST API `/api/*` cũ, không giữ frontend Next.js, không giữ tương thích
  dữ liệu DPAPI từ bản Windows (không giải mã được DPAPI trên Linux → người dùng đăng
  nhập lại; các file JSON khác có thể đọc được nếu tương thích schema).
- Không tái tạo chính xác pixel/GLSL của 10 WebGL shaders.
- Không làm packaging .deb/AppImage trong phạm vi này (chỉ build binary + hướng dẫn
  chạy); có thể thêm sau.
- Không import/migrate file dữ liệu từ bản Windows (`preferences.json`,
  `sessions.json`, `user_lists.json`, `cache/`); người dùng đăng nhập lại từ đầu.
  Tên field JSON vẫn giữ tương thích để dễ đối chiếu, nhưng secret (cookie, Web API
  key) lưu trong vault AEAD như mục 5.4.
- Không cần một binary chạy chung Ubuntu 22.04/24.04 — build từ source trên máy đích.
- Không có telemetry, không có server/proxy trung gian.

### Anti-goals (coi như thất bại nếu xảy ra)
- Dùng Electron/Tauri/WebKitGTK/browser để render UI.
- Dựng HTTP server nội bộ hoặc IPC qua loopback TCP.
- Load toàn bộ ảnh/thư viện/85k Discord catalog vào RAM một cách không giới hạn.
- Chạy animation/repaint liên tục khi cửa sổ ẩn hoặc idle.
- Tự viết lại Steam CM protocol từ đầu.

## 3. Ràng buộc & quyết định đã chốt

- Ngôn ngữ: Rust (rustc 1.93 đã có trên máy), edition 2021/2024 tuỳ crate.
- Steam protocol: `steamkit-rs = "1.0.2"` (LGPL-2.1; license của project là MIT —
  dependency động/liên kết tĩnh là chấp nhận được trong phạm vi nội bộ, giữ đúng
  thông báo license).
  - Crate có sẵn: QR auth (`begin_auth_session_via_qr`), credentials auth +
    `IAuthenticator`/`CredentialsAuthSession`, `SteamApps::request_free_license`,
    PICS, `SteamFriends` (persona), `SteamUnifiedMessages` (raw unified service),
    `SteamUser` (logon/playing state), callback manager, discovery/connection.
  - Crate **không có API bậc cao** cho `ClientGetUserStats` /
    `ClientStoreUserStats2` và schema KeyValue — phần này tự implement trong crate
    ta (gửi raw message + protobuf từ `steamkit-rs-protos`, tự viết binary KeyValue
    reader giống `SteamKit2.KeyValue.TryReadAsBinary`).
  - Nếu phát hiện thiếu API khác (vd `Player.GetOwnedGames#1`), gọi qua raw
    `SteamUnifiedMessages` với protobuf tương ứng; không fork crate trừ khi bắt buộc.
- Không có service/database ngoài; dữ liệu local dạng JSON.
- Tên thư mục crate: `rust/` ở root repo hiện tại (giữ nguyên source cũ để tham
  chiếu/port), package `ultra-steam-manager`, binary `ultra-steam-manager`.

## 4. Các approach đã cân nhắc

- **A. Một binary nguyên khối, egui + tokio, bỏ tầng web (chọn).**
  Ưu: RAM thấp nhất, ít tầng nhất, UI gọi trực tiếp core qua channel.
  Nhược: phải viết lại UI bằng egui; shader WebGL → ambient canvas CPU.
- **B. Workspace core lib + daemon REST (axum) + egui client gọi HTTP.**
  Ưu: giữ contract cũ, dễ headless/test độc lập. Nhược: thêm RAM/CPU, thêm tầng
  serialization; không cần cho mục tiêu RAM. (Có thể thêm CLI subcommand sau này
  vào A nếu cần headless.)
- **C. Rust backend + giữ UI Next.js trong Tauri/WebKitGTK.** Loại: RAM cao
  (150–300 MB+), trái yêu cầu egui/RAM thấp.

## 5. Kiến trúc

### 5.1 Cấu trúc crate

```
rust/
├── Cargo.toml                 # package ultra-steam-manager, [lib] + [[bin]]
├── assets/
│   ├── fonts/*.ttf            # 9 font OFL có đầy đủ dấu tiếng Việt (nhúng khi build)
│   └── icons/                 # icon PNG/SVG nhúng hoặc vẽ bằng painter
└── src/
    ├── main.rs                # khởi tạo runtime + eframe app
    ├── lib.rs                 # export core để test không cần GUI
    ├── app.rs                 # CoreHandle, command/event channels, vòng đời app
    ├── models.rs              # DTO/domain: AccountProfile, GameItem, AchievementItem,
    │                           # StatItem, GameSamData, IdlingStatus, TimedUnlockerState,
    │                           # CardFarmerState, FreeSteamDealItem, DiscordRpcStatus,
    │                           # AppPreferences, các trạng thái auth...
    ├── storage.rs             # XDG paths, JSON load/save atomic (tmp+rename), caches
    ├── secrets.rs             # vault mã hoá refresh token/cookie/API key
    ├── steam/
    │   ├── mod.rs             # SteamEngine: session gate, login/logout/switch,
    │   │                      # reconnect, persona, auto-resume, library merge
    │   ├── auth.rs            # QR session manager, credentials+guard state machine
    │   ├── stats.rs           # raw ClientGetUserStats / ClientStoreUserStats2 handler,
    │   │                      # CRC retry, unlocker/stats mutations, temp game session
    │   ├── schema.rs          # binary KeyValue parser + SAM schema + local user stats bin
    │   └── local.rs           # Linux Steam paths, loginusers.vdf, libraryfolders.vdf,
    │                          # appmanifest_*.acf, community XML, Web API, local stats
    ├── services/
    │   ├── artwork.rs         # 4-tier artwork + artwork_v3.json cache + local librarycache
    │   ├── free_games.rs      # store search + StoreBrowseService + 15m cache
    │   ├── discord_rpc.rs     # Unix socket discord-ipc-N, detectables cache, activity
    │   ├── automation.rs      # Timed Unlocker + Card Farmer loops
    │   ├── vdf.rs             # VDF/ACF text parser
    │   └── search.rs          # normalize tiếng Việt, tiered search, fuzzy
    ├── ui/
    │   ├── mod.rs             # eframe::App impl, routing, overlays
    │   ├── state.rs           # UI mirror state + event ingestion
    │   ├── theme.rs           # 18 presets (port tokens), fonts, ambient canvas
    │   ├── i18n.rs            # vi-VN + en-US dictionaries
    │   ├── widgets.rs         # Button, Modal, ToggleSwitch, Tabs, Toast, Tooltip,
    │   │                      # NumberStepper, ProgressRing, SelectDropdown, GameCard...
    │   ├── shell.rs           # titlebar, sidebar, global search, tray/minimize
    │   └── views/
    │       ├── sign_in.rs
    │       ├── library.rs     # games + favorites, filters/sort/batch idling UI
    │       ├── idling.rs
    │       ├── sam.rs
    │       ├── timed_unlocker.rs
    │       ├── card_farmer.rs
    │       ├── auto_idle.rs
    │       ├── free_games.rs
    │       └── settings.rs
    └── util.rs
```

### 5.2 Concurrency & giao tiếp UI ↔ Core

- Chạy `tokio` runtime `current_thread` (1 worker thread) trên thread nền riêng; UI
  egui chạy trên main thread (eframe yêu cầu main thread trên một số nền tảng).
- **Actor Core**: struct `Core` sở hữu tất cả service/state (SteamEngine, Automation,
  DiscordRpc, FreeGames, Artwork, Storage). Nhận `Command` qua
  `tokio::sync::mpsc::UnboundedSender<Command>`; phát `Event`/state snapshot về UI
  qua channel; đồng thời cập nhật `Arc<RwLock<BootstrapSnapshot>>` để UI đọc trạng
  thái mới nhất mỗi frame.
- UI gửi command (không block): `BeginQrLogin`, `SubmitGuardCode`, `LoginCredentials`,
  `SelectLocalAccount`, `SwitchAccount`, `Logout`, `UpdatePreferences`, `IdleToggle`,
  `IdleStart/Stop/Set/StopAll/Rotate`, `SetAutoIdle`, `LoadSam`, `CommitSam`,
  `ResetSam`, `UnlockerConfig/Start/Stop`, `FarmerScan/Start/Stop`, `LoadFreeGames`,
  `ClaimFreeGame`, `ToggleFavorite`, `RefreshLibrary`, `UpdatePresence`,
  `DiscordTriggerSync`, `OpenUrl`, `Quit`.
- Core gọi `ctx.request_repaint()` (egui Context clone) khi trạng thái đổi; khi
  ambient animation bật, UI tự `request_repaint_after(1/fps)` và dừng khi cửa sổ ẩn/
  unfocused (trừ khi `ambientForceMotion`).
- Các thao tác mạng dài (fetch games/SAM/free games/artwork) chạy async trong Core,
  không block UI; UI hiển thị trạng thái loading tương ứng.
- Lock: tránh giữ lock khi `.await`. Dùng `tokio::sync::Mutex` cho session/SAM gate
  giống bản C# (`_sessionGate`, `_samGate`), `RwLock`/mutex ngắn cho state.

### 5.3 HTTP & ảnh

- `reqwest` với `rustls-tls` (không cần OpenSSL), timeout theo từng request như bản
  gốc (10–25s), User-Agent `UltraSteamManager/1.1`.
- Ảnh artwork: tải async → decode bằng `image` (jpeg/png/webp) xuống kích thước hiển
  thị (cover 1x ~ 600×900 hoặc theo card size, banner) → upload texture egui.
  LRU cache texture bounded (vd 60 ảnh) + disk cache `~/.cache/.../artwork/<appId>_<kind>`
  để tránh refetch; ưu tiên local Steam `appcache/librarycache` nếu có.
- QR code: render challenge URL bằng crate `qrcode` → texture trong suốt.

### 5.4 Lưu trữ & đường dẫn Linux

- Root: `$XDG_DATA_HOME/ultra-steam-manager` (mặc định
  `~/.local/share/ultra-steam-manager`) với các file giữ format tương thích bản C#:
  - `preferences.json` (AppPreferences, đầy đủ field + default như bản gốc)
  - `sessions.json` (activeAccountKey + accounts, refresh token đã mã hoá)
  - `user_lists.json` (favorites, autoIdleAppIds/Enabled, timedUnlocker settings/queue)
  - `cache/games_<steamId>.json`, `cache/artwork_v3.json`,
    `cache/discord_detectable_v1.json`, `cache/schemas/UserGameStatsSchema_<appId>.bin`
- Ghi atomic: ghi file `.tmp-<rand>` rồi `rename`; tạo thư mục nếu thiếu.
- Secrets (`secrets.rs`): mã hoá AEAD ChaCha20-Poly1305 các secret (refresh token,
  sessionid/steamLoginSecure cookie, Steam Web API key) khi lưu. Key lấy từ
  Secret Service (GNOME Keyring) qua crate `keyring` nếu có; fallback: file
  `secrets.key` (32 byte random, mode 0600) trong thư mục data — tương đương threat
  model DPAPI user-scope (bảo vệ file bị copy/đọc bởi user khác, không chống root).
  Không log secret.
- Logging: stderr simple log khi có `--verbose`/`RUST_LOG`; không ghi log file mặc định.

### 5.5 Steam Engine (chi tiết parity)

- **Login/QR/Credentials/Guard**: port state machine từ `SteamKitEngine.cs`:
  - QR: tạo `SteamClient` tạm, connect timeout 12s, `BeginAuthSessionViaQR`
    `DeviceFriendlyName="Ultra Steam Manager"`, `IsPersistentSession=true`; session
    id random hex; status `waiting/scanned/approved/expired/error`; theo dõi
    `challenge_url_changed`; poll tới 3 phút, clamp polling interval 2–5s; thành công
    → logon bằng refresh token, lưu account.
  - Credentials: connect tạm, `BeginAuthSessionViaCredentials` với authenticator tự
    implement cung cấp prompt (device_code/email_code/device_confirm), hỗ trợ user
    nhập mã 5 ký tự gửi `send_steam_guard_code`, chờ device confirm tối đa 25s;
    polling kết quả trong background; trả `authenticated` / `guard_required` / `error`
    (message tiếng Việt như `TranslateAuthError`).
  - Logon chính: `SteamUser::log_on` với `AccessToken`, nhận `LoggedOn`,
    `AccountInfo` (persona), `LicenseList`, `PlayingSessionState`; đăng ký callback,
    set persona, lấy avatar/persona qua Community XML; lưu account; broadcast
    `ClientGamesPlayed`.
  - Reconnect: nếu socket rớt ngoài ý muốn → backoff 3, 6, 12, 20s dùng lại refresh
    token; anti-away mỗi 45s.
- **Idling**: giữ nguyên thuật toán:
  - Pool hiệu dụng = `unlocker_overlay` + `farmer_overlay` + `manual` (distinct).
  - ≤ 32 app → gửi nguyên pool. > 32: pinned = overlay distinct take 16; phần còn
    lại chia batch `slots_per_batch = 32 - pinned.len()`, rotation 15 phút, batch
    index mod; UI thấy batch hiện tại, batch count, next rotation time.
  - `ClientGamesPlayed` với `client_os_type` và danh sách `GamePlayed`; app đầu tiên
    (hoặc shortcut app khi danh sách rỗng) mang `game_extra_info = custom_status`;
    shortcut dùng `GameID` app type Shortcut, mod_id = u32::MAX.
  - Khi `PlayingSessionBlocked` và user chủ động idle → gửi
    `ClientKickPlayingSession { only_stop_game: false }` rồi broadcast lại.
  - Trước khi gửi batch: app nào chưa có license → gọi `RequestFreeLicense` (async,
    cache `licensed`/`requested`), thành công thì broadcast lại.
  - Heartbeat 45s (rotate batch nếu tới hạn + gửi lại packet).
  - Local mode không idle được trừ khi có token CM đã lưu cho cùng SteamID (upgrade
    tự động như bản gốc), nếu không → lỗi hướng dẫn đăng nhập QR/credentials.
- **SAM**: port đầy đủ:
  - Tự implement `ClientMsgHandler`-tương đương trong steamkit-rs: gửi raw
    `EMsg::ClientGetUserStats` / `EMsg::ClientStoreUserStats2` với JobID, chờ
    response (`ClientGetUserStatsResponse` / `ClientStoreUserStatsResponse`) theo
    jobId/gameId, timeout 8–10s.
  - Trước khi gọi: đảm bảo có license (RequestFreeLicense) và tạm thời đưa app vào
    `ClientGamesPlayed` (chờ ~220ms), sau đó khôi phục batch.
  - Schema: parse binary KeyValue (`UserGameStatsSchema_<appId>.bin`) — cấu trúc
    `gamename`, `stats/<statId>/...`, `bits/<bitIndex>/name/display/...`; field
    permission bit 2 = server-protected; type 1/INT, 2/FLOAT, 3/AVGRATE, 4/ACHIEVEMENTS;
    localized name/desc ưu tiên `vietnamese` khi language vi-VN, `english` khi en-US;
    icon URL `https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/<appId>/<icon>`.
  - Schema nguồn: response CM → cache file → local Steam appcache stats.
  - Raw stats map statId→u32, achievement_blocks unlock_time → bit mask + timestamps.
  - Compose `GameSamData`: global percentages từ
    `ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2` (cache memory,
    timeout 6s), làm tròn 2 chữ số; stats default/giải mã int/float (round 4).
  - Achievement update: tính mask mới bỏ qua protected bits, gửi StoreUserStats2; nếu
    `eresult != OK` hoặc `stats_out_of_date` → refetch schema/stats, tính lại, retry 1
    lần; cập nhật crc/mask/unlock times (ts hiện tại cho bit mới bật).
  - Stats update: encode float bằng `f32::to_bits`, int bằng round→u32; bỏ qua
    protected; gửi StoreUserStats2; lỗi → thông báo.
  - Local mode: chỉ xem; nếu có CM token cùng SteamID thì tự upgrade; không thì lỗi.
    Override local mode trong bộ nhớ (không ghi disk) giống bản C# nếu cần parity UI.
  - Web API fallback khi có API key: `GetSchemaForGame/v2`, `GetPlayerAchievements/v1`,
    `GetGlobalAchievementPercentagesForApp/v2`.
- **Library**: merge như mục 1: CM Unified Player.GetOwnedGames (khi SteamKit),
  Web API nếu có key, Community XML (`profiles/<id>/games?tab=all&xml=1`, kể cả
  fallback `data-profile-gameslist`), local ACF, PICS licenses (loại license expired),
  local achievement counts; bỏ qua 228980, 250820; sort playtime desc rồi name;
  artwork enrich; cache disk + memory, refresh flag.
- **Free license claim**: `request_free_license([parent?, appId])`, timeout 10s, xử
  lý kết quả & message như bản gốc; xoá memory games cache khi thành công.

### 5.6 Các service khác (parity)

- **LocalSteam (Linux)**:
  - Dò Steam path theo thứ tự: `$STEAM_PATH`/`STEAM_HOME` nếu có,
    `~/.steam/steam`, `~/.steam/root`, `~/.local/share/Steam`,
    `~/.var/app/com.valvesoftware.Steam/.local/share/Steam`,
    `~/snap/steam/common/.local/share/Steam`; cache 30s.
  - `IsSteamRunning`: quét `/proc/*/comm` tìm `steam` (cache 6s) — không spawn process.
  - Active account: từ `loginusers.vdf` (`MostRecent`, `Timestamp`); trên Linux không
    có registry `ActiveProcess\ActiveUser`.
  - `loginusers.vdf`, `libraryfolders.vdf`, `appmanifest_*.acf`, `appcache/stats/*`,
    `appcache/librarycache/*` parse/đọc giống bản gốc.
  - Community profile XML `?xml=1` lấy steamID/avatarFull; cache memory.
  - VDF text parser: port 1:1 (`VdfTextParser.cs`) sang Rust.
- **Artwork**: port 4-tier `ArtworkResolverService.cs`; cache `artwork_v3.json`;
  local `appcache/librarycache/{appId}/**` + flat layout; StoreBrowseService
  `GetItems/v1` batch 85; CDN HEAD 3.5s; test-server title normalize + store search
  fallback; lưu ý URL local `/api/art/...` không còn — thay bằng đường dẫn file local
  truyền trực tiếp cho image loader.
- **FreeGamesService**: port 3 query steam search (VN/US specials, trending popular
  new) → parse `items[].logo` `/steam/apps/(\d+)/` → StoreBrowseService metadata
  (VN context, fallback US cho giveaway thiếu) → `FreeSteamEventsCatalog`, TTL 15m.
- **DiscordRpc (Linux IPC)**: kết nối Unix domain socket
  `$XDG_RUNTIME_DIR/discord-ipc-0..9` (fallback `/tmp/discord-ipc-N`, flatpak
  `$XDG_RUNTIME_DIR/app/com.discordapp.Discord/discord-ipc-N`), frame 8-byte header
  LE (opcode u32, length u32) + JSON; handshake v1 client_id; SET_ACTIVITY + đọc
  reply kiểm tra ERROR; PING→PONG; clear activity; backoff 3.5/8/15/30s; catalog
  `https://discord.com/api/v9/applications/detectable` cache 5 ngày (chỉ load khi
  bật RPC; lưu map gọn appId→id, normTitle→id); resolve client id chọn game custom
  hoặc game đang idle đầu tiên; official Steam app id 1441992353979170936; 3-tier
  payload fallback; refresh 25s; status messages vi/en.
- **Automation**:
  - Timed Unlocker: port vòng lặp từ `AutomationEngine.cs`: lấy game đầu queue,
    `GetSamData`, lọc chưa achieved & không protected & (skipHidden? không hidden),
    sort globalPercent desc; chờ random min..=max giây; cập nhật achievement 1 cái;
    recent unlocks tối đa 40; lỗi/hết session dừng sạch; persist settings/queue;
    overlay idling `unlocker` [appId] khi bật idleWhileUnlocking.
  - Card Farmer: HTTP client cookie header, scrape trang 1..5
    `steamcommunity.com/my/badges/?l=english`, regex `(\d+)\s+card\s+drops?\s+remaining`,
    `/gamecards/(\d+)`, `([\d.,]+)\s*hrs\s+on\s+record`, extract badge title (strip
    span/tag, html decode); yêu cầu đủ cookies; loop 5 phút; partition active/queued
    (ưu tiên 1 game có playtime ≥ 2h drops thấp nhất; nếu không thì 24 game playtime
    cao nhất); reconcile drops completed/this session; overlay idling `farmer`.
- **Search**: normalize tiếng Việt NFKD bỏ dấu + đ→d, lower, gộp space; tokenized
  tiered match (exact/prefix/word/acronym/substring) + typo tolerance (có thể dùng
  crate `strsim` hoặc `fuzzy-matcher`/`nucleo`); giữ hành vi/ranking tương đương
  `src/lib/search.ts`; áp dụng cho Games Library, Global Search, queue pickers,
  Discord game picker, SAM achievement filter.
- **i18n**: port đầy đủ `vi-VN.ts` và `en-US.ts` (kể cả FAQ, About); language đổi
  tức thì; có interpolation `{{count}}`, `{{name}}`...

### 5.7 UI (egui/eframe)

- Window: frameless (`decorations(false)`), kích thước mặc định ~1200×780, min size;
  titlebar custom với drag (`ViewportCommand::StartDrag`), minimize/maximize/close;
  double-click titlebar maximize; hỗ trợ Wayland/X11. Close → ẩn vào tray nếu
  `closeToTray` (cần crate `tray-icon`; nếu tray không khả dụng trên desktop thì
  thu nhỏ thay vì ẩn hẳn và hiện toast hướng dẫn). `startMinimized`: khởi động ẩn.
- Style: port `ThemeTokens` + 18 presets từ `src/theme/presets.ts` (đủ màu/contrast
  như bản gốc); font active áp dụng toàn app (đăng ký 1 font family đang chọn để tiết
  kiệm RAM); custom background image: chọn file (rfd crate) → decode, lưu đường dẫn/
  bản nén vào data dir, hiển thị làm nền, pause ambient.
- Ambient canvas: với 10 animated theme, vẽ nền bằng `egui::Painter` (gradient nhiều
  lớp/hạt) theo `shaderId`, intensity, parallax theo con trỏ, FPS cấu hình
  (24/30/60); dùng `request_repaint_after`; ngừng hoàn toàn khi minimized/hidden/
  unfocused trừ khi `ambientForceMotion`. 8 static theme: nền tĩnh, không repaint.
- Các màn hình/luồng theo mục Goals; dùng `ScrollArea::show_rows`/virtualized grid
  cho library/achievements để RAM không tăng theo số item; texture ảnh LRU bounded;
  tooltip disable theo preference; toast stack; modal confirm đúng nội dung như i18n.
- SignInView: 3 tab (Local / QR / Credentials), hiển thị trạng thái Steam
  installed/running, danh sách tài khoản local (Most Recent badge, timestamp), saved
  sessions có switch/remove, QR hiển thị ảnh + trạng thái + regenerate/cancel, guard
  modal theo guardKind/hint.
- Main: Titlebar + Sidebar (nav + persona state/custom status + quick search Ctrl+K +
  stop all idling + idling count) + content views:
  - Library/Favorites: grid cover (600×900) hoặc banner, filter, sort, search, card
    actions (idle/SAM/favorite/pin discord/auto-idle), Idle All + batch info +
    next-batch countdown/rotate, free-giveaway banner.
  - Idling: danh sách active, stop từng game/stop all.
  - Free Games: 2 section, claim, open store, refresh, ends-at, prices.
  - SAM overlay: achievements/stats tabs, rarity 5 bậc, filters/sort/search, hidden
    blur/spoiler, protected badge+tooltip, pending summary, unlock/lock all/selected,
    discard, commit, confirm modal; stats table edit + commit.
  - Timed Unlocker, Card Farmer, Auto-Idle: như mục Goals và i18n.
  - Settings overlay 6 tab như i18n; gồm upload background, preview theme (đơn giản
    hoá bằng chính ambient canvas), font list.
  - Global Search modal (Ctrl+K): tìm game + achievement (theo hành vi
    `GlobalSearchModal.tsx`), điều hướng mở SAM/library.
- Tray menu: Open / Hide / Quit; icon từ `backend/app.ico` hoặc `public/logo-64.png`
  (cần chuyển/đóng gói PNG 64).

## 6. Hiệu năng & ngân sách RAM

- Runtime: tokio `current_thread`; không thread pool lớn; eframe/egui 1 render thread
  (winit event loop main thread).
- Release profile: `lto = "thin"` (hoặc fat nếu build chậm chấp nhận), `codegen-units
  = 1`, `panic = "abort"`, `strip = true`, `opt-level = "s"`.
- Kỷ luật RAM:
  - Không giữ ảnh gốc full-res: decode resize trước khi tạo texture; LRU texture cache
    ≤ 60 entry; ảnh không hiển thị thì giải phóng texture.
  - Games/achievements render virtualized.
  - Discord detectable catalog chỉ load khi `discordRpcEnabled` (lazy như bản gốc);
    map lưu gọn (HashMap<i32, u64> ID dạng u64/số + title map), có thể release khi
    tắt RPC.
  - Schema cache/SAM cache có giới hạn (LRU vài game gần nhất); không cache toàn bộ
    library schema.
  - HTTP response stream parse (không giữ toàn bộ trang HTML lớn lâu dài).
  - Khi cửa sổ ẩn/minimized: không repaint, không animation, không polling UI; core
    vẫn chạy timer idling/session tối thiểu (heartbeat 45s).
- Đo đạc: thêm lệnh/feature nhỏ hoặc dùng `/proc/self/status VmRSS` log qua
  `--mem-report` để kiểm chứng trên Ubuntu; test kịch bản: khởi động → tray idle 5
  phút; mở library 1000 games; mở SAM game 1000 achievements; bật ambient 60fps.

## 7. Testing & verification

- Unit test (không cần GUI/Steam account):
  - `vdf.rs`: parse loginusers/libraryfolders/appmanifest mẫu (kể cả escape/comment).
  - `schema.rs`: binary KeyValue reader + parse `UserGameStatsSchema_*.bin` fixture +
    `UserGameStats_*.bin` fixture (tự tạo fixture bằng cách encode binary VDF theo
    format Valve hoặc tái sử dụng logic test của bản C#).
  - SAM mask computation (unlock/lock/protected/bit 31), CRC retry flow với mock
    transport, stats int/float encode.
  - Library merge/dedupe/sort, artwork title normalize/test-server inheritance,
    URL builders.
  - FreeGames JSON fixture parsing; Discord frame encode/decode + catalog parse +
    client id resolve; card farmer HTML parsing + partition/reconcile; timed unlocker
    candidate selection/loop logic (dùng mock clock hoặc interval ngắn); search
    normalization/ranking với từ tiếng Việt.
  - Storage atomic write/load, preferences JSON patch, secrets roundtrip.
- HTTP mock (`wiremock`/`httpmock`) cho Web API / Community XML / StoreBrowse /
  steam search / badges HTML.
- Core actor test: gửi Command, nhận Event/snapshot (không cần GUI) cho các luồng
  preferences, favorites, auto-idle, unlocker config, library cache.
- **Live testing ngay trong quá trình implement** (đã xác nhận có tài khoản
  Steam/Discord thật): đặt **spike/smoke test protocol thật sớm** làm gate đầu tiên
  (SteamKit connect + QR/credentials login + gửi raw `ClientGetUserStats` trên 1 game
  sở hữu) trước khi xây UI; mỗi phase kết thúc bằng E2E live: đăng nhập QR/
  credentials/local, idle 1 game & >32 games, SAM read/commit, free games claim,
  card farmer (cookie thật), Discord RPC, đo RSS. Mock/unit test vẫn được viết song
  song để chạy nhanh và không phụ thuộc mạng/tài khoản.
- Thủ công trên Ubuntu (tài liệu trong README-vi): build, chạy, checklist live ở
  trên, đo RSS.
- CI/check cục bộ: `cargo fmt --check`, `cargo clippy -- -D warnings`,
  `cargo test`. (Không thêm CI GitHub trừ khi được yêu cầu.)

## 8. Rủi ro & giảm thiểu

- **steamkit-rs chưa đủ API / bug**: ưu tiên dùng raw protobuf + gửi message qua
  `SteamClient` (như `SamUserStatsMsgHandler`); nếu crate thiếu method nội bộ cần
  thiết, xem xét vendor/patch crate (giữ license LGPL) hoặc mở rộng bằng wrapper.
  Spike sớm: đăng nhập QR/anonymous + gửi raw `ClientGetUserStats` trước khi làm UI.
- **Steam protocol thay đổi / VAC**: giữ nguyên disclaimer; không inject game; dùng
  đúng EMsg/EResult như bản gốc.
- **egui không có WebGL shaders**: chấp nhận ambient CPU đơn giản hơn; ưu tiên
  không tăng CPU/RAM; nếu cần có thể thêm `wgsl`/`glow` shader sau (ngoài phạm vi).
- **Font tiếng Việt**: nhúng TTF OFL (Be Vietnam Pro + 8 font còn lại) để chạy
  offline; kiểm tra glyph dấu tiếng Việt trước khi chốt.
- **Tray trên Ubuntu/GNOME**: `tray-icon` phụ thuộc AppIndicator; fallback an toàn
  (minimize + toast) để app vẫn dùng được.
- **Linux paths/Steam chạy Flatpak/Snap**: hỗ trợ nhiều path; nếu không tìm thấy,
  vẫn dùng được SteamKit QR/credentials.
- **DPAPI thay thế**: không transfer được session Windows; ghi rõ trong README.

## 9. Việc còn lại cho builder

- Chia phase theo hướng: (0) spike protocol Steam thật + fixture/mock harness,
  (1) core services/storage/steam engine, (2) UI shell + views, (3) polish/parity +
  đo RSS + README.
- Chọn crate cụ thể cho từng phần (fuzzy search, QR, tray, image, file dialog,
  keyring) sau khi kiểm tra tính khả dụng trên Ubuntu và chi phí RAM/binary.
- Quyết định chi tiết UI layout/spacing (giữ tinh thần dark obsidian glass, đủ
  chức năng; không cần pixel-perfect CSS).
- Xác nhận `steamkit-rs` hỗ trợ `SteamUnifiedMessages` gọi `Player.GetOwnedGames#1`
  và `RequestFreeLicense` callback; chọn EOSType gửi lên CM (Linux hay Windows10
  như bản gốc) sau khi test thực tế.
- Chia nhỏ thành các plan phase (spike protocol → core services → UI → polish/đo RAM).