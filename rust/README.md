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
  `<data_dir>/secrets.key` (mode `0600`) thay vì keyring Secret Service. Hữu ích
  cho E2E/headless không có keyring.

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