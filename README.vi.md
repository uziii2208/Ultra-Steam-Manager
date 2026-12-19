<div align="center">
  <img src="photos/UltraSteamManager.png" alt="Logo Ultra Steam Manager" width="128" height="128" />

  <h1>Ultra Steam Manager</h1>

  <p>
    <strong>Phần mềm miễn phí tất-cả-trong-một cho Steam trên Windows: Quản lý Thành tựu (SAM), Treo Toàn Bộ Thư Viện Game 24/7, Cày Thẻ Bài Steam, Săn Game Free -100% và Discord Rich Presence theo từng game.</strong>
  </p>

  <p>
    <a href="./README.md">English</a>
    &nbsp;·&nbsp;
    <a href="./README.vi.md"><strong>Tiếng Việt (Bản đầy đủ)</strong></a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/phiên%20bản-Open%20Beta%20Version-0ea5e9?style=flat-square" alt="Open Beta Version" />
    <img src="https://img.shields.io/badge/miễn%20phí-100%25%20Freeware-10b981?style=flat-square" alt="100% Freeware" />
    <img src="https://img.shields.io/badge/hệ%20điều%20hành-Windows%2010%20%2F%2011%20(x64)-1e293b?style=flat-square" alt="Windows x64" />
    <img src="https://img.shields.io/badge/nền%20tảng-.NET%2010%20%2B%20WebView2%20%2B%20SteamKit2-6366f1?style=flat-square" alt=".NET 10 + WebView2 + SteamKit2" />
    <a href="https://github.com/uziii2208"><img src="https://img.shields.io/badge/tác%20giả-%40uziii2208-181717?style=flat-square&logo=github" alt="Tác giả @uziii2208" /></a>
  </p>

  <br />

  <img src="photos/showcase-dashboard.png" alt="Giao diện chính Ultra Steam Manager — Thư viện Steam, Treo Game, Discord RPC và nền WebGL Cực Quang" width="100%" />
</div>

<br />

## Tại sao nên dùng Ultra Steam Manager?

Thay vì phải cài và mở song song 4 phần mềm rời rạc từ thời Windows 7 — SAM cũ để chỉnh thành tựu, công cụ dòng lệnh để treo giờ/cày thẻ, tự canh SteamDB săn game giảm `-100%`, rồi cài thêm script ngoài để hiện game đẹp trên Discord — **Ultra Steam Manager** gom gọn toàn bộ vào một ứng dụng Desktop không viền duy nhất viết bằng `.NET 10`, `SteamKit2` và `WebView2`.

**Miễn phí 100% trọn đời, không khóa gói Pro, không quảng cáo, không thu thập dữ liệu.** Toàn bộ 18 chủ đề giao diện, 10 hiệu ứng đồ họa WebGL và 9 bộ font hỗ trợ đầy đủ dấu tiếng Việt đều mở sẵn.

| Tính năng | Dùng nhiều công cụ rời rạc | Ultra Steam Manager |
| :--- | :--- | :--- |
| **Quản lý Thành tựu & Stats (SAM)** | Giao diện WinForms cũ, danh sách phẳng khó lọc | Đồng bộ trực tiếp `EMsg.ClientStoreUserStats2`, hào quang 5 bậc hiếm, hẹn giờ mở khóa tự nhiên |
| **Treo Giờ Chơi Toàn Bộ Thư Viện** | Giới hạn 32 game hoặc mở nhiều tiến trình tốn RAM | Chạy nội bộ qua 1 kết nối SteamKit2 CM, nút **Treo tất cả** tự xoay tua thông minh 32 game/lô |
| **Cày Thẻ Bài Steam (Card Farming)** | Cấu hình tay file JSON phức tạp | Quét tự động số thẻ còn lại và xếp hàng cày ngay trong giao diện |
| **Săn Game Free `-100%` trên Steam** | Phải tự theo dõi Reddit / SteamDB | Quét trực tiếp các đợt tặng game/DLC `0₫` vĩnh viễn + nút **Nhận vào tài khoản** 1 chạm |
| **Discord Rich Presence Theo Game** | Dễ hiện sai game khi đang treo nhiều tựa game | Ghim đích danh 1 tựa game bất kỳ kèm ảnh bìa gốc & đồng hồ chơi qua Discord IPC Windows |
| **Mức tiêu thụ RAM & GPU** | Nặng như Electron hoặc đốt GPU kể cả khi đang chơi game | `.NET 10` Workstation GC, ngủ đông WebView2 khi ẩn khay hệ thống (`TrySuspendAsync`), **0% GPU** khi Alt-Tab chơi game |

---

## Các phân hệ chính

### 1. Quản lý Thành tựu & Chỉ số Thống kê (SAM Thế Hệ Mới)
Đọc và ghi trực tiếp lên máy chủ Valve UGS (`ClientGetUserStats` / `ClientStoreUserStats2`), tự động giữ phiên `ClientGamesPlayed` và cập nhật `crc_stats` — không cần tải hay cài đặt tựa game hàng trăm GB lên ổ cứng.

- **Phân hạng độ hiếm 5 cấp độ**: Hiển thị trực quan tỷ lệ mở khóa toàn cầu (*Huyền thoại `<1%`*, *Sử thi*, *Hiếm*, *Ít gặp*, *Phổ biến*) kèm lớp làm mờ chống spoil cho thành tựu ẩn.
- **Mở hàng loạt & Hẹn giờ tự nhiên**: Chọn từng thành tựu, mở/khóa nhanh toàn bộ, chỉnh sửa thông số `int`/`float`, hoặc lên lịch mở giãn cách ngẫu nhiên qua **Mở thành tựu hẹn giờ (Timed Unlocker)**.

<p align="center">
  <img src="photos/showcase-sam.png" alt="Trình quản lý Thành tựu SAM trên Cyberpunk 2077 với 5 cấp độ hiếm và đồng bộ Steam CM trực tiếp" width="100%" />
</p>

---

### 2. Phòng Studio 10 Hiệu ứng Đồ họa WebGL1 & Tùy biến Font Tiếng Việt
Không chỉ là chế độ tối đổi màu đơn điệu. Ứng dụng tích hợp **10 shader GLSL ES 1.00 chạy mượt trong 1 lượt vẽ** (cùng 8 chủ đề màu tĩnh và 9 bộ font chuẩn tiếng Việt như *Be Vietnam Pro*, *JetBrains Mono*, *Unbounded*, *Chakra Petch*) xuyên qua các lớp kính mờ obsidian:

- **Bộ sưu tập 10 hiệu ứng độc bản**: *Sơn Mài Hoàng Kim* (vân sơn son Urushi & vảy vàng 24K/xà cừ), *Vịnh Hạ Long* (núi đá vôi parallax & sóng lân tinh sinh học), *Cực Quang*, *Synthwave*, *Tinh Vân*, *Tàn Lửa*, *Vực Thẳm*, *Hoa Anh Đào*, *Mạch Cyber*, và *Hoàng Kim Đen*.
- **Xem thử trực tiếp & Tinh chỉnh tức thì**: Di chuột qua từng thẻ trong **Cài đặt → Giao diện & Phông chữ** để xem hiệu ứng thật chuyển đổi dưới `1 ms`, tùy chỉnh **Cường độ (`30%–135%`)**, **Tốc độ khung hình (`24 / 30 / 60 FPS`)** và **Tương tác chuột (Mouse Parallax)**.

<p align="center">
  <img src="photos/showcase-webgl-studio.png" alt="Studio tùy biến 10 hiệu ứng WebGL1 trực tiếp với thanh chỉnh cường độ, FPS và tương tác chuột" width="100%" />
</p>

---

### 3. Radar Săn Game Free `-100%` (Nhận Vĩnh Viễn 0₫)
Tự động quét trực tiếp Steam Store để phát hiện các tựa game/DLC trả phí đang có sự kiện giảm giá **-100% (0₫ — nhận giữ vĩnh viễn)** cùng danh sách game Free-to-Play nổi bật. Cho phép bấm **Nhận vào tài khoản** 1 chạm qua SteamKit2 mà không cần mở trình duyệt.

<p align="center">
  <img src="photos/showcase-free-games.png" alt="Màn hình Săn Game Free -100% bản tiếng Việt trên nền hiệu ứng WebGL Sơn Mài Hoàng Kim" width="100%" />
</p>

---

### 4. Đăng nhập Bảo mật Cục bộ & Chuyển nhanh Nhiều Tài khoản
Hỗ trợ đầy đủ 3 phương thức: **Quét mã QR Steam Guard**, đăng nhập tài khoản/mật khẩu có 2FA, hoặc **nhận diện trực tiếp tài khoản từ Steam Client** đang cài trên máy.

- Token đăng nhập được mã hóa cục bộ bằng **Windows DPAPI** (gắn chặt với tài khoản Windows của chính bạn), tuyệt đối không gửi qua máy chủ trung gian nào.
- Lưu và chuyển đổi qua lại giữa nhiều tài khoản Steam trong 1 cú nhấp.

<p align="center">
  <img src="photos/showcase-signin.png" alt="Màn hình đăng nhập Steam hỗ trợ mã QR, kết nối Steam Client cục bộ trên nền WebGL Vịnh Hạ Long" width="100%" />
</p>

---

## Tối ưu sâu RAM & CPU trên Task Manager

Ứng dụng chạy nền cho game thủ phải đủ nhẹ để không ảnh hưởng tới FPS khi vào game thật:

- **`.NET 10` Workstation GC**: Tắt `ServerGarbageCollection` giúp engine cục bộ không chiếm dụng hàng chục GC heap theo số nhân CPU, cắt giảm trực tiếp hàng trăm MB RAM.
- **Ngủ đông WebView2 khi thu nhỏ xuống Khay hệ thống**: Khi bấm ẩn hoặc thu nhỏ xuống System Tray, giao diện WebView2 tự chuyển `MemoryUsageTargetLevel = Low`, gọi `TrySuspendAsync()` và thu hồi bộ nhớ làm việc (`EmptyWorkingSet`), trong khi tiến trình treo game C# vẫn chạy bền bỉ qua 1 kết nối duy nhất.
- **Tự động dừng WebGL về 0% GPU khi chơi game**: Ngay khi cửa sổ bị ẩn hoặc bạn Alt-Tab sang game toàn màn hình, vòng lặp đồ họa WebGL dừng hoàn toàn (`0% GPU / 0% CPU`) và tự khôi phục mượt mà nếu DirectX/Vulkan gây reset context.
- **Tối ưu hiển thị thư viện lớn**: Ưu tiên tải ảnh bìa `1x` (`600×900`, giảm 75% dung lượng RAM giải mã ảnh), phân trang thông minh qua `IntersectionObserver` cho thư viện hàng nghìn game/thành tựu, chỉ nạp danh mục 85.000 game Discord khi bạn bật RPC, và loại bỏ các vòng lặp re-render dư thừa.

---

## Yêu cầu Hệ thống & Cách sử dụng

### Yêu cầu (Windows 10 / 11 x64)
- **Hệ điều hành**: Windows 10 (1903+) hoặc Windows 11 (64-bit)
- **Môi trường chạy**: [.NET 10 Desktop Runtime](https://dotnet.microsoft.com/download/dotnet/10.0) & [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (có sẵn trên Windows 11)
- **Tùy chọn**: Steam Desktop Client (nếu dùng chế độ gắn trực tiếp tài khoản cục bộ) & Discord Desktop (nếu bật Discord Rich Presence)

### Khởi chạy nhanh
1. Giải nén gói phát hành `UltraSteamManager` vào thư mục bất kỳ.
2. Chạy tệp `UltraSteamManager.exe`.
3. Đăng nhập bằng **Mã QR Steam Guard**, **Tài khoản/Mật khẩu** hoặc **Steam Client cục bộ**.

---

## Bảo mật & Lưu ý sử dụng

- **Kết nối thẳng tới Valve**: Toàn bộ lưu lượng Steam đi trực tiếp từ máy bạn tới máy chủ Valve CM qua `SteamKit2`, không qua server trung gian, không tracking.
- **Sử dụng có trách nhiệm**: Không nên chỉnh sửa thành tựu hoặc chỉ số thống kê khi đang mở game nhiều người chơi có bảo vệ VAC (Valve Anti-Cheat). Phần mềm được phát hành miễn phí trọn đời (Freeware) phục vụ quản lý thư viện Steam cá nhân.

---

## Bản quyền & Tác giả

**Ultra Steam Manager — Open Beta Version** (Miễn phí 100% Freeware · Bảo lưu mọi quyền).
Thiết kế & phát triển bởi **[@uziii2208](https://github.com/uziii2208)** — [`github.com/uziii2208`](https://github.com/uziii2208).
