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