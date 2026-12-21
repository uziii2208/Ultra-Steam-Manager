# Ultra Steam Manager — Bản Rust native (Linux/Ubuntu)

Ultra Steam Manager là công cụ miễn phí tất-cả-trong-một cho Steam: quản lý thành tựu
(SAM), treo giờ chơi toàn bộ thư viện (idling/xoay tua 32 game/lô), săn game free
-100%, cày thẻ bài Steam, mở khoá thành tựu hẹn giờ, auto-idle khi khởi động, Discord
Rich Presence, 18 chủ đề giao diện (8 tĩnh + 10 hiệu ứng ambient), 9 bộ font tiếng Việt
và giao diện vi-VN/en-US.

Bản này là **bản port Rust native** thay thế backend C# + giao diện Next.js/WebView2
của bản Windows gốc: một binary duy nhất dùng `egui`/`eframe`, core actor chạy
`tokio current_thread` trên một thread nền, không Electron/Tauri/WebKitGTK, không HTTP
server nội bộ hay IPC loopback. Giao tiếp UI ↔ Core hoàn toàn qua channel trong tiến
trình. Toàn bộ giao thức Steam dùng `steamkit-rs` + protobuf raw; không có server trung
gian, không telemetry.

Phạm vi nền tảng: **Ubuntu/Linux desktop (X11 & Wayland)**. Không hỗ trợ Windows/macOS.

## Yêu cầu hệ thống

- Ubuntu/Linux desktop với X11 hoặc Wayland (đã kiểm chứng trên phiên Wayland thật).
- **Rust toolchain qua `rustup` ≥ 1.95** do `eframe 0.38.1` yêu cầu; đã build/test với
  `cargo 1.97.1` / `rustc 1.97.1` (`export PATH="$HOME/.cargo/bin:$PATH"`).
- Build: chỉ cần `rustup`/cargo + linker C; **không cần** GTK/WebKit/AppIndicator
  dev package. X11/Wayland/OpenGL được `winit`/`glutin` nạp động lúc chạy; binary
  release liên kết động chỉ với `libc`, `libssl`/`libcrypto`, `libdbus-1`,
  `libsystemd`, `libz`/`libzstd`, `libgcc_s` (kiểm tra bằng `ldd`; X11/Wayland/GL
  được nạp động lúc chạy).
- Runtime desktop: OpenGL/EGL (Mesa hoặc driver NVIDIA/AMD), thư viện client X11
  hoặc Wayland (`libxkbcommon`, `libwayland-client`, ... có sẵn trên Ubuntu desktop)
  và một session D-Bus.
  - `tray-icon 0.28` bật feature `ksni`: dùng `zbus`/`ksni` thuần Rust, **không cần**
    GTK/AppIndicator system library. Khi chạy, tray cần một
    `org.kde.StatusNotifierWatcher` trên D-Bus session; app thăm dò bằng `dbus-send`.
    Trên GNOME không có extension tray, app tự fallback thu nhỏ + toast thay vì ẩn hẳn.
  - `rfd 0.18` dùng feature `xdg-portal` (không cần GTK): hộp thoại chọn ảnh nền cần
    desktop portal lúc chạy; nếu portal không có, app trả `None` an toàn.
  - Secret vault: mặc định dùng keyring Secret Service (`gnome-keyring`/KWallet);
    nếu keyring không khả dụng, vault tự động fallback sang file key
    `<data_dir>/secrets.key` (mode `0600`). Đặt `USM_VAULT_BACKEND=file` để **buộc**
    dùng file backend ngay cả khi keyring hoạt động (hữu ích cho data dir tạm/CI).
- Tuỳ chọn: Steam Desktop Client (để dùng đăng nhập Local/gắn tài khoản local, đọc
  `loginusers.vdf`, ACF, library cache), Discord Desktop (cho Discord RPC qua Unix IPC
  socket).
- `dbus-send` (gói `dbus-user-session`/`dbus-bin`) cho việc thăm dò tray SNI.

## Build

```bash
cd rust
export PATH="$HOME/.cargo/bin:$PATH"

cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Release profile trong `rust/Cargo.toml` (không đổi): `opt-level = "s"`, `lto = "thin"`,
`codegen-units = 1`, `panic = "abort"`, `strip = true`.

Binary: `rust/target/release/ultra-steam-manager`.

Ghi chú vendor: `steamkit-rs 1.0.2` được vá đúng một dòng `#[cfg(target_os = "windows")]`
trong `rust/vendor/steamkit-rs` (nối qua `[patch.crates-io]`) để compile trên Linux.
Các binary phụ `usm_cli` / `steam_spike` (headless CLI kiểm chứng Phase 1–4) vẫn giữ
nguyên cách dùng như trong `rust/README.md`.

## Chạy và các cờ dòng lệnh

```bash
./target/release/ultra-steam-manager [OPTIONS]
```

| Cờ | Mô tả |
|---|---|
| `--version` | In `ultra-steam-manager 1.2.0` rồi thoát (exit 0). |
| `--help` | In hướng dẫn sử dụng rồi thoát (exit 0). |
| `--mem-report` | Đọc `/proc/self/status` (`VmRSS`/`VmHWM`) của chính tiến trình CLI, in JSON `{"vmRssKb":…,"vmHwmKb":…}` rồi thoát (exit 0). Không khởi tạo GUI. Lỗi đọc → stderr, exit 1. |
| `--data-dir <path>` | Dùng `<path>` làm thư mục dữ liệu cho cả Core (preferences, sessions, cache, vault) lẫn UI (đường dẫn ảnh nền tùy chỉnh, Settings). Hỗ trợ cả dạng `--data-dir=<path>`; lặp lại thì lần cuối thắng. Giá trị rỗng/thiếu → lỗi cú pháp. |
| `--verbose` | Bật chẩn đoán khởi động ra stderr (in phiên bản + `data_dir`), **không** ghi file log và không bao giờ in secret/token/cookie. |

Mặc định (không cờ) là mở GUI. Cờ lạ hoặc tham số thừa → in lỗi + usage ra stderr,
exit code `2`. Phân tích tham số nằm trong `parse_args` (có unit test matrix).

### Thư mục dữ liệu và vault

`--data-dir` nếu có sẽ ghi đè mặc định. Nếu không, `default_data_dir()` chọn theo thứ
tự:

1. `USM_DATA_DIR` (nếu không rỗng)
2. `$XDG_DATA_HOME/ultra-steam-manager`
3. `$HOME/.local/share/ultra-steam-manager`
4. `./.ultra-steam-manager`

Các biến môi trường liên quan:

- `USM_DATA_DIR` — thư mục dữ liệu (preferences, sessions, cache, ảnh nền đã nhập,
  `secrets.key`).
- `USM_VAULT_BACKEND=file` — buộc Secret Vault dùng file key
  `<data_dir>/secrets.key` (mode `0600`) thay vì keyring Secret Service, kể cả khi
  keyring hoạt động. Khi keyring không khả dụng, vault tự động fallback sang file
  backend; biến này chỉ cần khi muốn buộc dùng file backend (vd. data dir tạm/CI).
- `USM_STEAM_PATH` — ghi đè đường dẫn cài đặt Steam khi dò tự động.

Refresh token, Web API key và cookie `sessionid`/`steamLoginSecure` được mã hoá AEAD
trong vault, không ghi plaintext ra JSON và không bao giờ in ra log. UI Settings chỉ hiển
thị trạng thái đã đặt/chưa đặt (masked) và ô nhập mới; không prefill secret. Cookie chỉ
được gửi tới `steamcommunity.com` (cho Card Farmer); UI không gửi cookie.

## Tính năng & phím tắt

- **Đăng nhập** (`SignIn`): 3 tab Local / QR / Credentials. Hiển thị trạng thái Steam
  cài đặt/đang chạy, tài khoản local (badge Most Recent, timestamp), danh sách phiên đã
  lưu (switch/sign out/remove), QR có nút Regenerate (không có nút Cancel riêng — huỷ
  phiên bằng cách chuyển sang tab khác hoặc khi phiên hết hạn/lỗi), Steam Guard theo
  `guardKind` (`device_code`, `email_code`, `device_confirm`) + hint; tự resume phiên
  đã lưu (refresh token) khi khởi động.
- **Thư viện & Yêu thích**: lưới cover (600×900) hoặc banner, tìm kiếm tiếng Việt không
  dấu + acronym + typo-tolerant, lọc (All / Has achievements / Idling / Has cards),
  sắp xếp (playtime/recent/name/achievements/cards), thao tác từng thẻ (idle/SAM/
  favorite/pin Discord/auto-idle), Idle All, thông tin lô 32 game + đếm ngược xoay tua,
  banner game free. Danh sách được virtualize bằng `ScrollArea::show_rows`.
- **Idling**: danh sách game đang treo kèm đồng hồ, trạng thái lô hiện tại/đếm ngược lô
  kế tiếp, dừng từng game / dừng tất cả (có hộp thoại xác nhận).
- **SAM overlay**: 2 tab Achievements/Stats, phân hạng độ hiếm 5 bậc (Common →
  Legendary), lọc/sắp xếp/tìm kiếm, thành tựu ẩn theo cơ chế spoiler (bấm để hiện),
  badge + tooltip cho `protected_by_server`, tóm tắt thay đổi đang chờ (pending),
  unlock/lock tất cả hoặc mục chọn, discard, commit có modal xác nhận; bảng stats sửa
  giá trị int/float + commit. Danh sách achievements/stats virtualize bằng
  `ScrollArea::show_rows`.
- **Free Games**: 2 mục (Giveaways -100% và Trending Free), nút Nhận (claim), mở Store,
  Refresh, ngày kết thúc, giá gốc/giá free.
- **Timed Unlocker**: cấu hình interval min/max, bật/tắt idle khi mở khoá (`idleWhile`
  + overlay idling), bỏ qua thành tựu ẩn, xây queue từ thư viện, Start/Stop, status
  hiện tại (game kế tiếp, thành tựu kế tiếp, đếm ngược, số đã mở trong phiên, tổng còn
  lại), danh sách recent unlocks (tối đa 40).
- **Card Farmer**: cảnh báo + link cấu hình cookie khi thiếu, các ô metric (active/
  queued/completed/drops phiên/next check), danh sách active/queued/completed; Start/
  Stop + Scan (scan thủ công).
- **Auto-Idle**: chọn danh sách game tự động treo khi khởi động, bật/tắt, chọn tất cả,
  chạy ngay, xoá hết; được lưu xuống `user_lists.json` qua Core.
- **Settings overlay 6 tab**:
  - *General*: language vi-VN/en-US, card style cover/banner, 4 toggle (close to tray,
    start minimized, anti-away, disable tooltips).
  - *Appearance*: 18 chủ đề (8 tĩnh + 10 animated) có preview stage bằng ambient canvas,
    cường độ, FPS 24/30/60, mouse parallax, 9 font tiếng Việt, ảnh nền tùy
    chỉnh (chọn file qua rfd, xử lý/lưu vào data dir) + xoá.
  - *Discord*: bật/tắt, mode auto/custom, chọn game (tìm theo tên), custom state, show
    button, client id, mở Discord Developer Portal, lưu + sync, hiển thị trạng thái kết
    nối/game active.
  - *Steam API & Cookie*: ô nhập Web API key + `sessionid`/`steamLoginSecure` (password
    field, không prefill), trạng thái masked đã đặt/chưa, Save (chỉ gửi khi có nhập) và
    Clear (có xác nhận).
  - *FAQ*: 5 mục collapsible port verbatim từ i18n gốc.
  - *About*: tên, tác giả, mô tả, 3 pillars, license, phiên bản app.
- **Global Search (Ctrl+K)** (khi đã đăng nhập): tìm game + achievement (ranking giống
  bản React, tối đa 24 kết quả, game trước rồi achievement), mở SAM hoặc toggle idle.
- **Shell**: cửa sổ frameless (decorations tắt), titlebar tự vẽ (kéo cửa sổ, minimize/
  maximize/double-click maximize/close), sidebar thu gọn/mở rộng, cây nav, persona +
  custom status, nút quick search Ctrl+K, Stop All Idling, đếm số game đang idle;
  toast stack, modal xác nhận, tooltip theo preference.
- **Tray & cửa sổ**: menu Open / Hide / Quit (icon `rust/assets/logo-64.png`), close-
  to-tray, start-minimized. Nếu tray không khả dụng (thiếu SNI watcher), đóng cửa sổ sẽ
  thu nhỏ; toast hướng dẫn xuất hiện ở khung hình hiển thị đầu tiên sau khi khôi phục
  thay vì ẩn hẳn. start-minimized cũng hiện cửa sổ + toast (trừ khi Core khởi tạo lỗi:
  cửa sổ vẫn hiện để thấy thông báo lỗi).
- **Giao diện**: nền ambient vẽ bằng CPU `egui::Painter` (10 hiệu ứng animated theo
  `shaderId`, có parallax và FPS cấu hình; tự dừng repaint khi ẩn/thu nhỏ; khi mất focus
  vẫn chạy nếu preference nội bộ `ambientForceMotion` bật — mặc định bật và không có
  control trong UI); 8 theme tĩnh và ảnh nền tùy chỉnh không repaint animation; texture
  cache LRU ≤ 60 ảnh.

## Checklist kiểm thử live (thủ công trên máy Ubuntu)

Các thao tác có ghi lên tài khoản Steam thật được đánh dấu **[cần đồng ý]** — chỉ chạy
khi bạn là chủ tài khoản và chấp nhận thay đổi (xem ghi chú Ruling 18 bên dưới). Nên
dùng app test và khôi phục lại trạng thái sau khi thử.

Chuẩn bị thư mục tạm sạch:

```bash
cd rust
export PATH="$HOME/.cargo/bin:$PATH"
rm -rf /tmp/usm-gui-test
export USM_DATA_DIR=/tmp/usm-gui-test USM_VAULT_BACKEND=file
./target/release/ultra-steam-manager
```

- [ ] **Khởi động / cờ CLI**: `--version`, `--help`, `--mem-report`,
  `--data-dir <path>`, `--verbose`; cờ lạ → exit 2.
- [ ] **Đăng nhập QR**: quét QR bằng Steam Mobile, xác nhận trên điện thoại; app vào
  main view. Thử chuyển tab để huỷ phiên rồi quay lại bấm Regenerate QR.
- [ ] **Đăng nhập Credentials**: nhập username/password; xử lý 3 dạng Steam Guard
  (device code, email code, device confirm); sai mã hiện lỗi, không treo.
- [ ] **Đăng nhập Local**: với Steam Client đang cài/chạy, chọn tài khoản local có badge
  Most Recent; Connect thành công.
- [ ] **Tài khoản đã lưu**: đăng nhập ≥2 tài khoản, switch qua lại, sign out/remove;
  khởi động lại app tự resume phiên đã lưu.
- [ ] **Thư viện**: hiển thị đủ game, tìm tiếng Việt không dấu/acronym/typo, lọc/sắp
  xếp, cover/banner, yêu thích, mở SAM, pin Discord, auto-idle, free banner; Idle All
  + đếm ngược lô khi >32 game.
- [ ] **Idling**: treo 1 game và >32 game (quan sát xoay tua lô 32 + đếm ngược); dừng
  từng game và Stop All (có xác nhận).
- [ ] **SAM — chỉ đọc**: mở game có achievement, xem 2 tab, rarity, filter/sort/search,
  ẩn hiện spoiler, protected badge, xem stats.
- [ ] **SAM — ghi [cần đồng ý]**: chọn 1 achievement trên app test, commit qua modal xác
  nhận, kiểm tra trên Steam; thử discard, unlock/lock all, sửa stats và khôi phục.
- [ ] **Free Games**: refresh catalog, mở Store; **claim [cần đồng ý]** một game free.
- [ ] **Timed Unlocker**: cấu hình interval + toggle + queue, Start/Stop, xem status và
  recent unlocks; **[cần đồng ý]** khi thực sự mở khoá.
- [ ] **Card Farmer**: chưa có cookie → thấy cảnh báo + link Settings; cấu hình cookie
  thật trong Settings → Scan/Start **[cần đồng ý]**; xem metrics + active/queued/
  completed.
- [ ] **Discord RPC**: bật trong Settings khi Discord Desktop đang chạy; kiểm tra
  trạng thái connected + active game + nút "View on Steam"; tắt RPC → trạng thái tắt.
- [ ] **Tray**: menu Open/Hide/Quit; close-to-tray (bật) ẩn vào tray, mở lại được;
  close-to-tray (tắt) thoát hẳn; start-minimized khởi động ẩn vào tray; trên desktop
  không có tray → thu nhỏ + toast.
- [ ] **Giao diện**: 18 theme preview (8 tĩnh + 10 animated), intensity/FPS/parallax,
  9 font (kiểm tra dấu tiếng Việt), đổi vi-VN/en-US tức thì, ảnh nền tùy chỉnh (chọn
  file, hiển thị, pause ambient, xoá).
- [ ] **Global Search**: Ctrl+K mở/đóng, tìm game + achievement, Enter/click mở SAM hoặc
  toggle idle; Esc/X/backdrop đóng và xoá query.
- [ ] **Thoát gracefully**: đóng app qua titlebar/tray Quit; tiến trình kết thúc sạch,
  không treo, không còn core thread.

## Checklist đo RSS & số đo thực tế

Cách đo: build release, chạy với data dir tạm (không đăng nhập, không ghi Steam), đọc
`VmRSS`/`VmHWM` từ `/proc/<pid>/status` của tiến trình chính (không cộng Steam/Discord);
riêng `--mem-report` đo `VmRSS`/`VmHWM` của chính tiến trình CLI lúc in báo cáo (không
khởi tạo GUI):

```bash
export PATH="$HOME/.cargo/bin:$PATH"
rm -rf /tmp/usm-rss && mkdir -p /tmp/usm-rss
USM_DATA_DIR=/tmp/usm-rss USM_VAULT_BACKEND=file \
  ./rust/target/release/ultra-steam-manager >/tmp/usm.out 2>/tmp/usm.err &
PID=$!
sleep 8
grep -E '^(VmRSS|VmHWM):' /proc/$PID/status
# ... đo lặp lại sau vài phút khi cửa sổ idle ...
kill -TERM $PID
```

Kịch bản spec §6:

- [x] `--mem-report` (JSON) — đã đo.
- [x] Khởi động cửa sổ → idle với data dir tạm (không đăng nhập) — đã đo VmRSS/VmHWM.
- [x] Tray idle ~5 phút — đã đo bằng `preferences.json` `{"startMinimized":true,
  "closeToTray":true}` (cửa sổ ẩn vào tray SNI thật `org.kde.StatusNotifierItem-…`,
  không cần đăng nhập; CPU idle ~0,1%).
- [ ] Library 1000 games — chưa đo (cần đăng nhập tài khoản Steam thật + thư viện lớn;
  theo Ruling 18 không tự đăng nhập/ghi dữ liệu).
- [ ] SAM game 1000 achievements — chưa đo (cần tài khoản + game có schema/achievement
  thật; chỉ đọc nhưng cần đăng nhập).
- [ ] Ambient 60fps — chưa đo với dữ liệu thật (cần đăng nhập để vào main view; có thể
  tự đo lại sau khi đăng nhập: bật theme animated + FPS 60 trong Settings → Appearance).

Mục tiêu spec: **< 40 MB RSS khi idle tray**, **~50–70 MB khi có cửa sổ** (mục tiêu
phấn đấu, không phải gate cứng). Số đo thực tế:

- **Ngày đo:** 2026-12-21 (log UTC 09:16–09:21Z).
- **Máy/phiên:** Ubuntu Linux kernel `7.0.0-48-generic`, GNOME Shell Wayland
  (`WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:0`), 16 CPU, ~31 GB RAM, GPU NVIDIA
  (driver 595.112.07 + Mesa 26.2.4 `libLLVM`).
- **Bản build:** release, `ultra-steam-manager 1.2.0`, profile `opt-level="s"` +
  `lto="thin"` + `strip=true`; commit nền `cb144e1` (HEAD khi đo; gồm các fix Task 6
  follow-up) + thay đổi Task 10; binary `target/release/ultra-steam-manager` =
  **20.563.456 bytes (~20,6 MB)**.
- **Cách đo:** chạy release với data dir tạm + `USM_VAULT_BACKEND=file`, không đăng
  nhập; đọc `VmRSS`/`VmHWM`/`Threads` từ `/proc/<pid>/status`; `--mem-report` chạy CLI
  riêng và in JSON `/proc/self/status` của chính tiến trình đó.

| Kịch bản | VmRSS | VmHWM | Ghi chú |
|---|---:|---:|---|
| `--mem-report` (CLI, thoát ngay) | 9.020 kB (~8,8 MB) | 9.020 kB | `{"vmRssKb":9020,"vmHwmKb":9020}` |
| Cửa sổ idle (sign-in, data dir sạch) sau 10 s | 140.944 kB (~138 MB) | 142.532 kB (~139 MB) | 11 thread; `RssAnon` 23.880 kB, `RssFile` 107.412 kB, `RssShmem` 9.652 kB |
| Cửa sổ idle sau 30 s | 140.948 kB (~138 MB) | 142.532 kB | 10 thread, CPU ~0,5%; ổn định, không tăng |
| Tray idle (startMinimized, ẩn tray SNI) sau ~10 s | 140.884 kB (~138 MB) | 142.008 kB (~139 MB) | tray đăng ký thật `org.kde.StatusNotifierItem-1184428-1` |
| Tray idle sau 60 s | 139.748 kB | 142.008 kB | 10 thread |
| Tray idle sau ~5 phút (09:21:05Z) | 143.424 kB (~140 MB) | 143.424 kB | CPU 0,1%, 10 thread; SIGTERM thoát sạch, không còn tiến trình |

**Kết luận so với mục tiêu:** cả hai mục tiêu **chưa đạt** — tray idle ~140 MB
(mục tiêu < 40 MB) và cửa sổ ~138–141 MB (mục tiêu 50–70 MB). Nguyên nhân chính là
mapping file-backed của driver đồ họa nạp động: `libLLVM.so.22.1` ~42 MB,
`libnvidia-gpucomp` ~22,5 MB, chính binary ~14,5 MB, `libnvidia-eglcore` ~9,5 MB,
`/dev/nvidiactl` ~9,5 MB, `libgallium` ~4,1 MB; cộng thêm ~24 MB anonymous
(egui/eframe + GL context) và ~9,7 MB shmem. Theo spec, parity tính năng được ưu tiên
hơn mục tiêu RAM; các số trên là số thật được báo cáo trung thực, chưa tối ưu thêm.

## Khác biệt so với bản Windows gốc

- **Ambient thay WebGL**: 10 hiệu ứng animated được mô phỏng bằng CPU (`egui::Painter`,
  gradient lớp + hạt/hình khối có giới hạn) thay vì GLSL ES 1.00; không pixel-exact,
  nhưng giữ tinh thần màu/chuyển động, parallax và FPS cấu hình.
- **Session/token**: bản Windows mã hoá bằng DPAPI (gắn tài khoản Windows). Linux không
  giải mã được DPAPI và không migrate dữ liệu Windows (`preferences.json`,
  `sessions.json`, `user_lists.json`, `cache/`); người dùng đăng nhập lại. Secret trên
  Linux lưu trong vault AEAD (key từ keyring Secret Service hoặc file key `0600`).
- **Tray**: dùng `tray-icon` + `ksni` (StatusNotifierItem qua D-Bus), thăm dò
  `org.kde.StatusNotifierWatcher` bằng `dbus-send`; không cần GTK/AppIndicator. Trên
  GNOME thiếu extension tray, tính năng tray tự fallback thu nhỏ + toast (không ẩn hẳn
  gây mất cửa sổ). Nhãn menu tray cố định tiếng Anh (`Open`/`Hide`/`Quit`).
- **Cookie Card Farmer**: chỉ gửi cookie tới `steamcommunity.com`; UI không gửi cookie.
- **Không có** packaging `.deb`/AppImage trong phạm vi này (chỉ build binary + hướng dẫn);
  không hỗ trợ Windows/macOS; không giữ REST API `/api/*` cũ.
- **Định dạng ngày/giờ**: hiển thị ngày UTC (ISO cho EN, dd/mm/yyyy cho VI) thay vì
  chuỗi locale đầy đủ; recent unlocks/ends-at dùng UTC.

## Sai khác/giới hạn đã biết (từ parity audit)

Các điểm sau đã được ghi nhận từ Task 1–9 và giữ nguyên (không phải blocker tính năng):

- SAM: thành tựu ẩn dùng nút spoiler bấm để hiện (không có blur như CSS); badge
  protected chỉ hiện sau khi reveal; draft stat giữ key không đổi; vài minor layout
  (chiều cao hàng cố định 62px).
- Card Farmer: nút Scan dùng lại nhãn i18n `common.refresh`/`common.processing` (không
  có key riêng).
- Sign In: checkbox "remember" chỉ là UI (Core/engine luôn lưu token phiên như cũ); lỗi
  empty Steam Guard dùng literal tiếng Việt từ engine (chưa có key i18n).
- Settings: preview ảnh nền tùy chỉnh hiển thị đường dẫn + preview token/shader thay vì
  decode lại wallpaper (wallpaper thật do shell vẽ); font sample dùng `brand.tagline`
  (không có key riêng); badge Achieved dùng `✓` + `sam.lockedState`.
- Theme/Settings: các màu pha trộn `color-mix`/alpha của bản CSS được xấp xỉ bằng phép
  trộn alpha/lerp trong egui (không pixel-exact).
- Timed Unlocker: draft min/max latching, recent unlocks UTC; nhãn "Xs" thay `mm:ss`.
- Auto-Idle: điều kiện chọn tất cả; toggle vẫn bấm được trong lúc commit; idling list
  khi lọc chỉ còn game idle hiện Stop All; tên sort dùng so sánh tự nhiên gần giống
  `Intl.Collator`.
- Tray menu không i18n; engine status pill đã sửa hiển thị OK/! kèm tooltip.
- Không có key i18n riêng cho một số chuỗi ngắn (Store, SAM, DC, Auto, ★/☆, "N HOT").
- `--mem-report` chỉ đọc `/proc/self/status`; không có chế độ đo tray tự động.

## Parity audit (spec §2 Goals / §5.7)

| Hạng mục | Kết quả |
|---|---|
| Đăng nhập 3 cách + guard + saved accounts | ✅ (Local/QR/Credentials, guardKind 3 dạng, switch/remove, Most Recent, status Steam) |
| Thư viện merge/favorites/search/card styles/actions | ✅ (cover/banner, lọc/sort/search VI, idle/SAM/favorite/pin Discord/auto-idle, Idle All, batch + countdown, free banner, virtualized) |
| Idling batch/countdown/stop all | ✅ (active list, timer, batch info + next-batch countdown + rotate now, stop từng game/all + confirm) |
| SAM 2 tab/rarity/hidden/protected/pending/confirm/stats | ✅ (virtualized; hidden dùng spoiler thay blur; protected badge+tooltip; pending summary; confirm modal 3 loại; stats edit+commit) |
| Unlocker config/queue/status/recent | ✅ (min/max, idle/skip hidden, queue builder, start/stop, status tiles, recent 40) |
| Farmer cookie warning/metrics/active/queued/completed | ✅ (cookie warning + Settings link, 5 metric tiles, 3 danh sách, Start/Stop/Scan) |
| Auto-idle persist | ✅ (`Command::SetAutoIdle` → engine + `user_lists.json`) |
| Free games 2 section/claim/open/refresh | ✅ (Giveaways + Trending, claim, Store, refresh, ends-at, prices) |
| Discord settings/status | ✅ (enable/mode/game picker/state/client id/portal/save/sync + live status) |
| Settings 6 tab/18 theme previews/9 font/custom bg/language/toggles/masked secrets | ✅ (6 tab, 8+10 preset preview ambient, 9 font OFL, rfd background + xoá, vi/en, 4 toggle, secret masked + save/clear) |
| Global search games+achievements | ✅ (Ctrl+K, game + achievement, cap 24, VI/acronym/typo/appId) |
| Tray | ✅ (Open/Hide/Quit, close-to-tray, start-minimized, SNI probe + fallback minimize+toast) |
| i18n vi/en | ✅ (port verbatim `vi-VN.ts`/`en-US.ts`, key parity test, FAQ/hero/pillars/tray keys) |
| RSS report | ✅ (`--mem-report` JSON `vmRssKb`/`vmHwmKb`; số đo thực tế ở trên) |
| Không placeholder/stub/TODO trong `rust/src` | ✅ (đã grep; các view đều là implementation thật) |
| Không rò rỉ secret ra log/UI | ✅ (không log token/cookie/key; Settings masked, không prefill) |

## Ruling 18 — đồng ý trước khi ghi dữ liệu thật

Không tự động chạy các thao tác **ghi** lên tài khoản Steam thật khi chưa có sự đồng ý
rõ ràng của chủ tài khoản: SAM unlock/lock/stat (`ClientStoreUserStats2`), claim free
license, đổi persona, chạy Timed Unlocker/Card Farmer thật, thay đổi cấu hình tài khoản.
UI được phép hiển thị nút/action nhưng người dùng phải chủ động bấm và chịu trách nhiệm
về thay đổi trên tài khoản của mình. Smoke test tự động chỉ dùng luồng đọc an toàn: mở
app với data dir tạm, không đăng nhập, xem trạng thái, thoát sạch. Nên thử trên app test
và khôi phục achievement/stat sau khi thử; không dùng khi game nhiều người chơi có bảo
vệ VAC đang mở.

## License & credit

- **Ultra Steam Manager** — MIT License, Copyright (c) 2026 **[@uziii2208](https://github.com/uziii2208)**.
  Thiết kế & phát triển bởi @uziii2208; bản Rust port giữ nguyên giấy phép MIT.
- 9 bộ font self-hosted (Be Vietnam Pro, Inter, Montserrat, Space Grotesk, Chakra Petch,
  Plus Jakarta Sans, Bungee, JetBrains Mono, Unbounded) phát hành theo SIL Open Font
  License — file giấy phép trong `rust/assets/fonts/*-OFL.txt`.
- `steamkit-rs` 1.0.2 — LGPL-2.1 (dùng với bản vá `#[cfg(target_os = "windows")]` trong
  `rust/vendor/steamkit-rs`), giữ đúng thông báo license.
- Các crate Rust khác (`eframe`/`egui`/`glow`, `tray-icon`, `rfd`, `image`, `tokio`,
  `reqwest`, `qrcode`, ...) theo giấy phép tương ứng của từng crate.
