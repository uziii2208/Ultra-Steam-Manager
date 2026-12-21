# Ultra Steam Manager — Rust core

Rust port của phần lõi Ultra Steam Manager. Plan 1 (Phase 1) hiện thực nền tảng
crate, model/preferences, secret vault, storage XDG, parser VDF/ACF, binary
KeyValue + SAM schema + local user stats, tìm kiếm tiếng Việt, job waiter cho
response Steam và CLI `steam_spike` để kiểm chứng giao thức Steam.

## Yêu cầu hệ thống

- Ubuntu/Linux (đã kiểm chứng trên Linux).
- Rust toolchain qua `rustup`/cargo (`rustc >= 1.89`, do `steamkit-rs` yêu cầu).
- Với secret vault dùng keyring Secret Service: cần `gnome-keyring`/`secret-service`
  đang chạy (hoặc backend file key), nhưng build/test không bắt buộc.
- Crate `steamkit-rs` 1.0.2 được vá một dòng `#[cfg(target_os = "windows")]`
  trong `rust/vendor/steamkit-rs` và nối qua `[patch.crates-io]` trong
  `Cargo.toml` để build được trên Linux.

## Build, test và lint

```bash
cd rust
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## `steam_spike` CLI

Lệnh kiểm chứng giao thức Steam (không ghi gì xuống đĩa):

```bash
# Đăng nhập anonymous, in "anon logon OK" khi thành công
cargo run --bin steam_spike -- anon

# Đăng nhập bằng QR (quét bằng Steam Mobile), rồi thử ClientGetUserStats thô
# cho một app bạn sở hữu (tuỳ chọn --app-id)
cargo run --bin steam_spike -- qr
cargo run --bin steam_spike -- qr --app-id <OWNED_APPID>
```

Luồng `qr` in ra URL và QR code trong terminal; quét và xác nhận trên Steam
Mobile (tối đa 3 phút). Sau khi đăng nhập thành công chương trình in
`steam_id=<id>`; nếu có `--app-id`, nó gửi `ClientGetUserStats` thô và in
`schema_len=<n> stats=<n> ach_blocks=<n>` (với game có achievement,
`ach_blocks >= 1`).

### Lưu ý bảo mật

- Không ghi token/refresh token ra đĩa hay log; token chỉ nằm trong bộ nhớ
  trong thời gian chạy `steam_spike qr`. Chương trình không in token.
- Không commit file chứa token hoặc credential; `.gitignore` đã chặn
  `rust/spike_token*`, và không hardcode credential trong source.
- Chỉ quét QR của phiên do chính chương trình tạo ra và không chia sẻ URL QR.

## Phạm vi Plan 1 (Phase 1)

Đã có: scaffolding crate, models/preferences, mã hoá secret vault, storage
XDG (atomic write/cache), parser VDF/ACF, binary KeyValue + SAM schema + local
user stats, tìm kiếm tiếng Việt không dấu, `JobWaiter` cho raw Steam response,
và spike `steam_spike` + live smoke anon/QR.

Chưa thuộc Plan 1 (sẽ làm ở Plan 2–4): Steam engine đầy đủ (Session/QR/Guard,
idling, SAM update stats, library merge, Web API/Community XML, artwork, free
games, Discord RPC, automation), GUI egui và Polish/release.

## Headless CLI (Phase 2)

`usm_cli` là CLI không giao diện cho các thao tác phiên Steam (đăng nhập QR/local,
tự động resume, đổi tài khoản, đăng xuất, cập nhật persona). Kết quả in JSON ra
stdout; lỗi in ra stderr; exit code `0` thành công, `1` lỗi runtime, `2` lỗi cú
pháp. Refresh token không bao giờ được in ra.

### Build và chạy

```bash
cd rust
cargo build --bin usm_cli
cargo run --bin usm_cli -- <command> [--data-dir <path>]
```

Cú pháp:

```bash
usm_cli [--data-dir <path>] <command>
```

`--data-dir` có thể đặt trước hoặc sau command; nếu lặp lại, lần cuối thắng.
Mặc định là `default_data_dir()` (`USM_DATA_DIR` → `$XDG_DATA_HOME/ultra-steam-manager`
→ `$HOME/.local/share/ultra-steam-manager` → `./.ultra-steam-manager`).

Các lệnh:

| Lệnh | Mô tả |
|---|---|
| `login qr` | Tạo phiên đăng nhập QR, in `QR URL:` + mã QR terminal, chờ tối đa 180s; in JSON tài khoản khi được duyệt |
| `login local [--steam-id <id>]` | Gắn tài khoản Steam local (mặc định tài khoản mới nhất trong `loginusers.vdf`) |
| `accounts` | In `activeAccountKey`, `savedAccounts`, `isSteamInstalled`, `isSteamRunning` (không mở CM session) |
| `status` | Gọi `initialize_and_auto_resume()` rồi in `activeAccount`, `isCmLoggedOn`, `savedAccounts`, `steamInstalled`, `steamRunning` (thêm `resumeError` nếu resume lỗi; exit 1 khi đó) |
| `switch <key>` | Chuyển sang tài khoản đã lưu (vd. `local:765...` hoặc `steamkit:765...`) |
| `logout [key]` | Đăng xuất/xoá phiên đã lưu; in `{"activeAccount": ...}` |
| `persona <state> [--custom <text>]` | Cập nhật persona (`Online`, `Busy`, `Away`, `Snooze`, `LookingToTrade`, `LookingToPlay`, `Invisible`); tự resume tài khoản active trước khi cập nhật |

### Biến môi trường

- `USM_DATA_DIR` — thư mục dữ liệu (preferences, sessions, cache, `secrets.key`).
- `USM_STEAM_PATH` — đường dẫn cài đặt Steam (ghi đè dò tự động `~/.steam/...`,
  `~/.local/share/Steam`, ...).
- `USM_VAULT_BACKEND=file` — buộc Secret Vault dùng key file
  `<data_dir>/secrets.key` (mode `0600`) thay vì keyring Secret Service, kể cả khi
  keyring hoạt động. Khi keyring không khả dụng vault tự động fallback sang file
  backend; biến này hữu ích cho E2E/headless muốn buộc file backend.

### E2E local (không cần quét QR)

```bash
cd rust
export PATH="$HOME/.cargo/bin:$PATH"
rm -rf /tmp/usm-e2e
export USM_DATA_DIR=/tmp/usm-e2e USM_VAULT_BACKEND=file

cargo run --bin usm_cli -- accounts
cargo run --bin usm_cli -- login local
cargo run --bin usm_cli -- status       # process mới: auto-resume tài khoản local
cargo run --bin usm_cli -- persona Away
cargo run --bin usm_cli -- accounts     # thấy personaState="Away"
cargo run --bin usm_cli -- logout       # activeAccount=null
```

Kiểm tra vault: `/tmp/usm-e2e/secrets.key` phải có mode `0600` và không có
refresh token dạng plaintext trong các file JSON.

### E2E QR (cần người quét bằng Steam Mobile)

```bash
rm -rf /tmp/usm-e2e-qr
export USM_DATA_DIR=/tmp/usm-e2e-qr USM_VAULT_BACKEND=file

cargo run --bin usm_cli -- login qr
# Quét QR và approve trên Steam Mobile → in JSON tài khoản và thoát (exit 0).
# Nếu không quét, lệnh tự kết thúc sau 180s với exit 1.

cargo run --bin usm_cli -- status
# Process mới tự resume từ refresh token đã lưu mã hoá: activeAccount != null,
# isCmLoggedOn = true.
```

Không chia sẻ URL QR hoặc file `secrets.key`/`sessions.json` chứa dữ liệu phiên.

## Headless CLI — lệnh Phase 3

Bổ sung các lệnh dữ liệu lõi Phase 3 vào `usm_cli`: thư viện game, đọc/ghi SAM
(SAM achievements/stats), treo game (idling), free games, nhận free license và
resolve artwork. Mọi kết quả vẫn in JSON pretty ra stdout (camelCase), lỗi ra
stderr, exit code `0` thành công / `1` lỗi runtime / `2` lỗi cú pháp.

### Các lệnh mới

| Lệnh | Mô tả | Output JSON |
|---|---|---|
| `library [--refresh]` | Hợp nhất thư viện game (Unified Player/PICS, Web API/Community XML, local ACF, cache + artwork); `--refresh` bỏ qua cache | mảng `GameItem` (`appId`, `name`, `playtimeMinutes`, …, artwork URL nếu có) |
| `sam <appId>` | Đọc achievements + stats SAM của app (read-only, schema cache/local/Web API fallback) | `GameSamData` (`appId`, `gameName`, `achievements[]`, `stats[]`, `source`) |
| `sam-unlock <appId> <achId>...` | Mở khoá 1+ achievement (ghi lên tài khoản Steam thật) | `GameSamData` sau khi ghi |
| `sam-lock <appId> <achId>...` | Khoá lại 1+ achievement (ghi lên tài khoản Steam thật) | `GameSamData` sau khi ghi |
| `sam-stat <appId> <statId> <value>` | Gán stat num = `value` (số thực hữu hạn; ghi lên tài khoản Steam thật) | `GameSamData` sau khi ghi |
| `idle <appId>...` | Đặt danh sách app treo (1+ app id), gửi broadcast In-Game rồi thoát | `IdlingStatus` |
| `idle-hold <seconds> <appId>...` | Đặt app treo, giữ phiên `seconds` giây (>= 1, heartbeat/timer engine chạy trong lúc sleep), chụp trạng thái cuối, rồi `stop_all_idling` | `{ "initial": IdlingStatus, "final": IdlingStatus }` |
| `idle-status` | Trạng thái idling hiện tại | `IdlingStatus` |
| `idle-stop` | Dừng toàn bộ treo game thủ công | `IdlingStatus` |
| `free-games [--refresh]` | Lấy catalog giveaway + free trending từ Steam Store (ngôn ngữ theo preference `language`; `--refresh` bỏ cache 15 phút) | `FreeSteamEventsCatalog` (`fetchedAtUnixMs`, `giveaways[]`, `trendingFree[]`) |
| `claim <appId> [--parent <parentAppId>]` | Nhận free license cho app/package (có thể cần `--parent` với DLC/package) | `{ "granted": bool, "message": string }` |
| `art <appId> [cover\|header\|hero]` | Resolve artwork 4 tầng (local librarycache → cache → StoreBrowse → fallback); kind mặc định `cover`; kind sai là lỗi cú pháp | `{ "localFile": "<path>" }`, `{ "url": "<url>" }` hoặc `null` |

Quy tắc:

- `library`, `sam`, `sam-unlock`, `sam-lock`, `sam-stat`, `idle`, `idle-hold`,
  `idle-status`, `idle-stop`, `claim` gọi `initialize_and_auto_resume()` trước
  (như `persona`); resume lỗi → in lỗi ra stderr và exit `1`. Không có tài khoản
  active thì `library` trả về `[]` (exit `0`).
- `free-games` và `art` không cần đăng nhập/CM session. `free-games` cần mạng;
  nếu Steam Store không truy cập được, service trả catalog rỗng (`giveaways: []`,
  `trendingFree: []`) và vẫn exit `0`.
- App id, parent app id, achievement/stat id phải hợp lệ: app id là số nguyên
  dương, `idle-hold` seconds >= 1, `sam-unlock`/`sam-lock` cần ít nhất 1
  achievement id, `sam-stat` value là `f64` hữu hạn (không NaN/inf), `--parent`
  cần giá trị. Tham số thừa/không rõ là lỗi cú pháp (exit `2`).
- **Cảnh báo SAM write:** `sam-unlock`, `sam-lock`, `sam-stat` ghi lên tài khoản
  Steam thật qua SteamKit CM. Chỉ chạy khi bạn thật sự muốn thay đổi dữ liệu
  achievement/stat (và nên chọn app test rồi khôi phục lại).
- `claim` gọi Steam Store; với app đã sở hữu có thể trả `granted: false` kèm
  thông báo (đã sở hữu/cần giỏ hàng/…). Không nhận giveaway lạ khi chưa có ý kiến
  chủ tài khoản.
- Lệnh nào cũng dùng chung `--data-dir <path>` (đặt trước/sau command) và các
  biến môi trường `USM_DATA_DIR`, `USM_STEAM_PATH`, `USM_VAULT_BACKEND=file` như
  trên.

### E2E Phase 3 (cần quét QR một lần cho tài khoản thật)

```bash
cd rust
export PATH="$HOME/.cargo/bin:$PATH"
rm -rf /tmp/usm-e2e-p3
export USM_DATA_DIR=/tmp/usm-e2e-p3 USM_VAULT_BACKEND=file

# 1. Đăng nhập QR (cần người quét bằng Steam Mobile; chờ tối đa 180s)
cargo run --bin usm_cli -- login qr

# 2. Xác nhận phiên CM đã đăng nhập
cargo run --bin usm_cli -- status        # isCmLoggedOn = true

# 3. Thư viện game (bỏ cache)
cargo run --bin usm_cli -- library --refresh

# 4. Đọc SAM của game sở hữu có schema (read-only)
cargo run --bin usm_cli -- sam 730

# 5. Treo game giữ phiên 8 giây, in trạng thái ban đầu/cuối rồi tự dừng
cargo run --bin usm_cli -- idle-hold 8 730

# 6. Catalog free games (nếu store.steampowered.com bị chặn sẽ trả list rỗng, exit 0)
cargo run --bin usm_cli -- free-games

# 7. Resolve artwork (local librarycache hoặc URL)
cargo run --bin usm_cli -- art 730 cover
cargo run --bin usm_cli -- art 730 header

# 8. Claim — chỉ chạy khi có sự đồng ý hoặc với app đã sở hữu
# cargo run --bin usm_cli -- claim 1794830

# 9. Kiểm tra vault, token mã hoá enc:v1 rồi dọn thư mục tạm
stat -c '%a %n' /tmp/usm-e2e-p3/secrets.key   # phải là 600
grep -o '"encryptedRefreshTokenBase64": *"[^"]*"' /tmp/usm-e2e-p3/sessions.json
# mọi giá trị ở trên phải có dạng "enc:v1:..." (không có refresh token plaintext)
rm -rf /tmp/usm-e2e-p3
```

SAM write E2E (`sam-unlock`, `sam-lock`, `sam-stat`) không chạy tự động vì thay
đổi dữ liệu tài khoản thật; khi cần, chạy trên app test và khôi phục:

```bash
cargo run --bin usm_cli -- sam-unlock <appId> <achievementId>
cargo run --bin usm_cli -- sam-lock <appId> <achievementId>
cargo run --bin usm_cli -- sam-stat <appId> <statId> <value>
```

## Headless CLI — lệnh Phase 4 (Discord RPC, Timed Unlocker, Card Farmer)

Bổ sung các lệnh điều khiển/kiểm tra ba dịch vụ nền Phase 4 vào `usm_cli`:
Discord Rich Presence (Unix IPC), Timed Achievement Unlocker và Card Farmer.
Mọi kết quả vẫn in JSON pretty ra stdout (camelCase), lỗi ra stderr, exit code
`0` thành công / `1` lỗi runtime / `2` lỗi cú pháp. Cookie
(`sessionid`, `steamLoginSecure`) và secret không bao giờ được in ra.

### Các lệnh mới

| Lệnh | Mô tả | Output JSON |
|---|---|---|
| `discord-status` | Đồng bộ Discord RPC một lần rồi in trạng thái (không tự resume tài khoản) | `DiscordRpcStatus` (`enabled`, `connected`, `activeGameAppId?`, `activeGameName?`, `statusMessage`) |
| `unlocker-status` | In trạng thái Timed Unlocker đang lưu | `TimedUnlockerState` |
| `unlocker-config --min <n> --max <n> [--no-idle] [--skip-hidden] [--queue] <appId...>` | Cấu hình interval (giây) và hàng đợi game; `--no-idle` tắt treo game khi mở khoá (mặc định bật), `--skip-hidden` bỏ qua achievement ẩn; `--queue` là marker tuỳ chọn trước danh sách app id | `TimedUnlockerState` sau khi lưu |
| `unlocker-start [--seconds <n>]` | Tự resume, chạy Timed Unlocker, giữ `n` giây (mặc định 0) rồi dừng và tắt hẳn | `{ "initial": TimedUnlockerState, "final": TimedUnlockerState }` |
| `unlocker-stop` | Dừng Timed Unlocker (tiến trình mới nên trạng thái là `isRunning: false`) | `TimedUnlockerState` |
| `farmer-status` | In trạng thái Card Farmer (không tự resume) | `CardFarmerState` |
| `farmer-scan` | Quét badge drops một lần (không tự resume; không có cookie thì trả `hasCommunityCookies: false` và không gọi mạng) | `CardFarmerState` |
| `farmer-start` | Tự resume, chạy Card Farmer một lần rồi dừng/tắt; thiếu cookie hoặc tài khoản → lỗi và exit `1` | `CardFarmerState` |
| `farmer-stop` | Dừng Card Farmer | `CardFarmerState` |

Quy tắc:

- `unlocker-config`: `--min`/`--max` nhận mọi số nguyên `i32` (kể cả `0`/âm —
  service tự clamp/mặc định: min mặc định 30 trong khoảng 5..3600, max mặc định
  90 trong khoảng min..7200). Thiếu hoặc sai giá trị số, app id không phải số
  nguyên dương, cờ lạ → lỗi cú pháp (exit `2`). Queue rỗng hợp lệ. Tên game lấy
  từ engine (tiến trình mới thường là `App <id>`).
- `unlocker-start`: `--seconds` phải là số nguyên không âm; thiếu giá trị, số âm
  hoặc cờ lạ → lỗi cú pháp. Lệnh gọi `start()` trước nên khi chưa đăng nhập sẽ
  lỗi tiếng Việt (`Vui lòng đăng nhập tài khoản Steam trước khi chạy Mở khóa hẹn giờ.`)
  và exit `1`; khi hàng đợi rỗng cũng exit `1`.
- `discord-status` không cần tài khoản Steam. Nếu Discord RPC bị tắt trong
  preferences (mặc định), trả `enabled: false`, `connected: false`,
  `statusMessage: "Đang tắt"` và vẫn exit `0` khi không có Discord Desktop.
  **Discord RPC cần Discord Desktop đang chạy** và expose Unix socket trong
  `$XDG_RUNTIME_DIR/discord-ipc-*` (fallback `/tmp`, `$TMPDIR`); thiếu socket
  thì service degrade an toàn (`connected: false`), không treo.
- Card Farmer cần `sessionid` + `steamLoginSecure` trong preferences (Cài đặt)
  và một tài khoản Steam đang đăng nhập; thiếu cookie thì `farmer-scan` trả
  `hasCommunityCookies: false` mà không gọi mạng, còn `farmer-start` lỗi
  `Vui lòng cấu hình cookie sessionid và steamLoginSecure trong Cài đặt để quét huy hiệu Steam Community.`
  và exit `1`.
- **Cảnh báo ghi dữ liệu thật:** `unlocker-start` có thể mở khoá achievement
  thật trên tài khoản Steam (khi có tài khoản active + queue); chỉ chạy khi có
  sự đồng ý của chủ tài khoản. E2E offline/CI chỉ chạy các lệnh an toàn
  (status/config/stop/scan không cookie), không chạy unlocker/farmer thật lên
  tài khoản Steam (Ruling 18).
- Mọi lệnh dùng chung `--data-dir <path>` (trước/sau command) và env
  `USM_DATA_DIR`, `USM_STEAM_PATH`, `USM_VAULT_BACKEND=file` (nên đặt cho
  temp data dir; nếu không có keyring vault cũng tự fallback file backend).

### E2E offline Phase 4 (không cần QR, không ghi dữ liệu Steam)

```bash
cd rust
export PATH="$HOME/.cargo/bin:$PATH"
rm -rf /tmp/usm-e2e-p4
export USM_DATA_DIR=/tmp/usm-e2e-p4 USM_VAULT_BACKEND=file

# Discord RPC tắt mặc định → enabled:false, connected:false, statusMessage:"Đang tắt", exit 0
cargo run --bin usm_cli -- discord-status

# Cấu hình unlocker + kiểm tra đã lưu
cargo run --bin usm_cli -- unlocker-config --min 10 --max 20 --queue 730 2406770
cargo run --bin usm_cli -- unlocker-status

# Chưa đăng nhập → lỗi "Vui lòng đăng nhập tài khoản Steam..." và exit 1
cargo run --bin usm_cli -- unlocker-start
cargo run --bin usm_cli -- unlocker-stop     # isRunning: false

# Card farmer không cookie → hasCommunityCookies:false (không gọi mạng)
cargo run --bin usm_cli -- farmer-status
cargo run --bin usm_cli -- farmer-scan
cargo run --bin usm_cli -- farmer-start      # lỗi cookie, exit 1
cargo run --bin usm_cli -- farmer-stop       # isRunning: false

rm -rf /tmp/usm-e2e-p4
```

Kiểm tra Discord Desktop (tuỳ chọn, chỉ để biết socket có sẵn không):
`ls "${XDG_RUNTIME_DIR:-/tmp}"/discord-ipc-* 2>/dev/null || echo "no Discord IPC socket"`.

## Phase 5 UI & polish

Phase 5 hoàn thiện GUI native egui/eframe (`ultra-steam-manager`) và Core actor
(`tokio current_thread` trên thread nền, giao tiếp qua channel + snapshot +
`request_repaint`). Toàn bộ hướng dẫn tiếng Việt (yêu cầu hệ thống, build, cờ CLI,
vault/dữ liệu, checklist live test, đo RSS thực tế, khác biệt bản Windows, Ruling 18
và license) nằm ở [`../docs/rust/README-vi.md`](../docs/rust/README-vi.md).

### Chạy GUI

```bash
cd rust
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
./target/release/ultra-steam-manager
```

Cờ dòng lệnh:

| Cờ | Mô tả |
|---|---|
| `--version` | In `ultra-steam-manager <APP_VERSION>` (vd. `1.2.0`) và thoát. |
| `--help` | In usage và thoát. |
| `--mem-report` | In JSON `{"vmRssKb":…,"vmHwmKb":…}` từ `/proc/self/status` rồi thoát (không mở GUI); lỗi đọc → exit 1. |
| `--data-dir <path>` (hoặc `--data-dir=<path>`) | Ghi đè thư mục dữ liệu cho cả Core lẫn `UltraApp::new_with_data_dir`; mặc định `USM_DATA_DIR` → `$XDG_DATA_HOME/ultra-steam-manager` → `$HOME/.local/share/ultra-steam-manager` → `./.ultra-steam-manager`. |
| `--verbose` | In thông tin khởi động (version + data dir) ra stderr; không ghi file log, không in secret. |

Cờ lạ/thiếu giá trị `--data-dir` → in lỗi + usage ra stderr, exit code `2`.
Vault dùng keyring Secret Service và tự động fallback sang file key khi keyring
không khả dụng; đặt `USM_VAULT_BACKEND=file` để buộc dùng file backend (vd. data
dir tạm/CI ngay cả khi keyring hoạt động).

Đã có đủ các view: SignIn (Local/QR/Credentials + Steam Guard, saved accounts),
Library/Favorites (virtualized, cover/banner, search VI không dấu, lọc/sort, actions,
Idle All + batch 32 + countdown, free banner), Idling, Free Games, SAM overlay
(achievements/stats virtualized, rarity, hidden spoiler, protected, pending, confirm,
stats commit), Timed Unlocker, Card Farmer, Auto-Idle, Settings 6 tab (18 theme
preview + ambient CPU, 9 font, custom background, language vi-VN/en-US, Discord,
Steam API/cookies masked), Global Search `Ctrl+K` (games + achievements, cap 24),
titlebar frameless + sidebar + tray Open/Hide/Quit + close-to-tray/start-minimized
với fallback thu nhỏ + toast khi thiếu SNI watcher.

### Kiểm chứng Phase 5

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`:
  **501 passed, 0 failed** (482 lib + 1 steam_spike + 8 main + 10 usm_cli).
- `cargo build --release` (profile `opt-level="s"`, `lto="thin"`, `codegen-units=1`,
  `panic="abort"`, `strip=true`): binary `target/release/ultra-steam-manager`
  **20.563.456 bytes (~20,6 MB)**.
- Live smoke read-only (2026-12-21, GNOME Wayland, temp data dir, không đăng nhập):
  `--version` → `ultra-steam-manager 1.2.0`; `--mem-report` →
  `{"vmRssKb":9020,"vmHwmKb":9020}`; cờ lạ exit 2; GUI chạy ổn định không panic,
  SIGTERM thoát sạch; tray SNI đăng ký thật (`org.kde.StatusNotifierItem-…`) với
  `startMinimized=true`.
- RSS thực đo (release, idle, chưa đăng nhập, 2026-12-21, GNOME Wayland): cửa sổ
  **VmRSS 140.944 kB (~138 MB, VmHWM 142.532 kB)**; ẩn tray SNI 5 phút
  **VmRSS 143.424 kB (~140 MB, CPU 0,1%)** (chi tiết +
  breakdown mapping và cách đo trong `docs/rust/README-vi.md`). Các mục tiêu <40 MB
  tray / 50–70 MB cửa sổ của spec **chưa đạt** trên máy này; phần lớn RSS đến từ
  driver OpenGL/Mesa/NVIDIA (`libLLVM` ~42 MB, `libnvidia-gpucomp` ~22 MB, ...). Số
  đo được báo cáo thật.

Parity audit đầy đủ (spec §2/§5.7), các sai khác nhỏ đã biết (SAM hidden dùng
spoiler thay blur, farmer Scan dùng lại nhãn refresh, ngày UTC, remember UI-only,
Ctrl+K close query, ...) và ghi chú Ruling 18 / license nằm trong
[`../docs/rust/README-vi.md`](../docs/rust/README-vi.md).
