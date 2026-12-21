//! Vietnamese (vi-VN, default) and English (en-US) localization.
//!
//! Every key from `src/i18n/vi-VN.ts` and `src/i18n/en-US.ts` is ported
//! verbatim as a flattened dotted key (nested objects and arrays included),
//! plus the two tray-unavailable toast strings added by the Rust UI.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Vi,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageOption {
    pub id: &'static str,
    pub label: &'static str,
    pub native_label: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaqItem {
    pub q: &'static str,
    pub a: &'static str,
}

struct Entry {
    key: &'static str,
    vi: &'static str,
    en: &'static str,
}

static ENTRIES: &[Entry] = &[
    Entry { key: "brand.author", vi: "by @uziii2208", en: "by @uziii2208" },
    Entry { key: "brand.authorHandle", vi: "@uziii2208", en: "@uziii2208" },
    Entry { key: "brand.freeForever", vi: "Miễn phí 100% • Mở khóa toàn bộ tính năng & giao diện", en: "100% Free • Every feature, shader & font unlocked" },
    Entry { key: "brand.license", vi: "Giấy phép MIT", en: "MIT License" },
    Entry { key: "brand.name", vi: "Ultra Steam Manager", en: "Ultra Steam Manager" },
    Entry { key: "brand.tagline", vi: "Quản lý thành tựu, treo giờ chơi, săn game free & cày thẻ bài Steam miễn phí 100%", en: "100% Free Steam Achievement Manager, Playtime Idler, Free Game Radar & Card Farmer" },
    Entry { key: "common.active", vi: "Đang chạy", en: "Running" },
    Entry { key: "common.all", vi: "Tất cả", en: "All" },
    Entry { key: "common.back", vi: "Quay lại", en: "Back" },
    Entry { key: "common.cancel", vi: "Hủy bỏ", en: "Cancel" },
    Entry { key: "common.clear", vi: "Xóa", en: "Clear" },
    Entry { key: "common.close", vi: "Đóng", en: "Close" },
    Entry { key: "common.confirm", vi: "Xác nhận", en: "Confirm" },
    Entry { key: "common.copied", vi: "Đã sao chép!", en: "Copied!" },
    Entry { key: "common.copy", vi: "Sao chép", en: "Copy" },
    Entry { key: "common.disabled", vi: "Đang tắt", en: "Disabled" },
    Entry { key: "common.enabled", vi: "Đang bật", en: "Enabled" },
    Entry { key: "common.free", vi: "Miễn phí", en: "Free" },
    Entry { key: "common.loading", vi: "Đang tải...", en: "Loading..." },
    Entry { key: "common.none", vi: "Không có", en: "None" },
    Entry { key: "common.offline", vi: "Ngoại tuyến", en: "Offline" },
    Entry { key: "common.online", vi: "Trực tuyến", en: "Online" },
    Entry { key: "common.processing", vi: "Đang xử lý...", en: "Processing..." },
    Entry { key: "common.refresh", vi: "Làm mới", en: "Refresh" },
    Entry { key: "common.reset", vi: "Đặt lại", en: "Reset" },
    Entry { key: "common.retry", vi: "Thử lại", en: "Retry" },
    Entry { key: "common.save", vi: "Lưu thay đổi", en: "Save Changes" },
    Entry { key: "common.saved", vi: "Đã lưu", en: "Saved" },
    Entry { key: "common.search", vi: "Tìm kiếm", en: "Search" },
    Entry { key: "common.selected", vi: "Đã chọn {{count}}", en: "{{count}} selected" },
    Entry { key: "common.showMore", vi: "Hiển thị thêm ({{count}})", en: "Show more ({{count}})" },
    Entry { key: "common.stopped", vi: "Đã dừng", en: "Stopped" },
    Entry { key: "discord.clientIdDesc", vi: "Mặc định đã cấu hình sẵn. Nếu bạn muốn dòng tiêu đề in đậm trên Discord mang tên riêng (VD: tên game yêu thích), hãy tạo ứng dụng miễn phí tại discord.com/developers/applications và dán Client ID vào đây.", en: "Pre-configured out of the box. To customize the bold app header name on Discord, create a free app at discord.com/developers/applications and paste its Client ID here." },
    Entry { key: "discord.clientIdLabel", vi: "Discord Application Client ID (Tùy chọn nâng cao)", en: "Custom Discord Application Client ID (Optional)" },
    Entry { key: "discord.clientIdPlaceholder", vi: "Để trống để dùng Client ID mặc định...", en: "Leave blank to use default Client ID..." },
    Entry { key: "discord.customStateLabel", vi: "Dòng trạng thái phụ trên Discord", en: "Custom secondary status line" },
    Entry { key: "discord.customStatePlaceholder", vi: "VD: Đang cày thành tựu 100% • Đang chơi trên Steam...", en: "e.g. Hunting 100% Achievements • Playing on Steam..." },
    Entry { key: "discord.enableDesc", vi: "Tự động kết nối tới ứng dụng Discord trên Windows qua giao thức IPC cục bộ.", en: "Connects automatically to your local Windows Discord client via IPC." },
    Entry { key: "discord.enableLabel", vi: "Bật hiển thị hoạt động đang chơi game trên Discord Desktop", en: "Display active game status on Discord Desktop" },
    Entry { key: "discord.modeAuto", vi: "Tự động theo game đang treo", en: "Auto (First currently idling game)" },
    Entry { key: "discord.modeCustom", vi: "Chọn 1 game cụ thể cố định", en: "Pin 1 Specific Game" },
    Entry { key: "discord.modeLabel", vi: "Chế độ chọn trò chơi hiển thị trên Discord", en: "Game selection mode for Discord" },
    Entry { key: "discord.openDevPortal", vi: "Mở Discord Developer Portal", en: "Open Discord Developer Portal" },
    Entry { key: "discord.pickGameLabel", vi: "Chọn trò chơi cụ thể muốn khoe trên Discord", en: "Choose the exact game to display on Discord" },
    Entry { key: "discord.pickGamePlaceholder", vi: "Tìm tên game hoặc AppID để hiển thị trên Discord...", en: "Search game title or AppID to showcase on Discord..." },
    Entry { key: "discord.saveButton", vi: "Lưu cấu hình Discord RPC", en: "Save Discord RPC Settings" },
    Entry { key: "discord.showButtonLabel", vi: "Hiển thị nút \"Xem trên Steam\" trên thẻ hồ sơ Discord", en: "Show \"View on Steam\" button on Discord profile card" },
    Entry { key: "discord.subtitle", vi: "Phát trực tiếp tên game cụ thể, ảnh bìa Steam chính thức, bộ đếm thời gian chơi và nút Xem trên Steam lên hồ sơ Discord của bạn.", en: "Broadcast any specific Steam game title, official Steam cover art, live elapsed timer, and a View on Steam button directly to your Discord profile." },
    Entry { key: "discord.tabTitle", vi: "Discord RPC", en: "Discord RPC" },
    Entry { key: "discord.title", vi: "Hiển thị hoạt động chơi game lên Discord (Rich Presence)", en: "Discord Rich Presence (Specific Game Showcase)" },
    Entry { key: "freeGames.claimButton", vi: "Nhận vào tài khoản", en: "Claim to Account" },
    Entry { key: "freeGames.claimingButton", vi: "Đang kích hoạt...", en: "Claiming..." },
    Entry { key: "freeGames.endsAtLabel", vi: "Kết thúc: {{date}}", en: "Ends: {{date}}" },
    Entry { key: "freeGames.freeBadge", vi: "MIỄN PHÍ 100%", en: "100% FREE" },
    Entry { key: "freeGames.giveawaysEmpty", vi: "Hiện tại chưa có game trả phí nào đang mở đợt giảm giá -100% (0₫). Hệ thống vẫn tự động theo dõi liên tục cho bạn!", en: "No paid games are running a -100% ($0.00) giveaway at this moment. Ultra Steam Manager checks automatically in the background!" },
    Entry { key: "freeGames.giveawaysTitle", vi: "Đang tặng miễn phí -100% (Nhận vĩnh viễn vào tài khoản)", en: "100% OFF Free-to-Keep Giveaways (Limited Time)" },
    Entry { key: "freeGames.openStoreButton", vi: "Mở Steam Store", en: "Open Steam Store" },
    Entry { key: "freeGames.refreshButton", vi: "Quét sự kiện mới", en: "Scan New Events" },
    Entry { key: "freeGames.subtitle", vi: "Tự động quét các đợt tặng vĩnh viễn giảm giá -100% (0₫) và các trò chơi miễn phí mới nổi bật trực tiếp từ máy chủ Valve.", en: "Live radar for 100%-OFF Free-to-Keep paid games ($0.00 promotions) and trending free releases directly from Valve Store servers." },
    Entry { key: "freeGames.title", vi: "Sự kiện Săn Game Free trên Steam", en: "Steam Free Games & Giveaway Events" },
    Entry { key: "freeGames.trendingTitle", vi: "Game Miễn Phí Mới & Sự Kiện Nổi Bật trên Steam", en: "Trending New Free Releases & Steam Events" },
    Entry { key: "games.autoIdleAdd", vi: "Thêm vào Tự động treo", en: "Add to Auto-Idle" },
    Entry { key: "games.autoIdleRemove", vi: "Gỡ khỏi Tự động treo", en: "Remove from Auto-Idle" },
    Entry { key: "games.batchInfo", vi: "Lô {{index}}/{{total}} • Đang phát {{batch}}/{{all}} game lên Steam CM", en: "Batch {{index}}/{{total}} • Broadcasting {{batch}}/{{all}} games to Steam CM" },
    Entry { key: "games.cardsRemaining", vi: "Còn {{count}} thẻ", en: "{{count}} cards left" },
    Entry { key: "games.emptyFavoritesDesc", vi: "Nhấn biểu tượng ngôi sao trên thẻ game bất kỳ để ghim vào danh sách này.", en: "Click the star icon on any game card to pin it here for instant access." },
    Entry { key: "games.emptyFavoritesTitle", vi: "Chưa có game yêu thích", en: "No favorite games yet" },
    Entry { key: "games.emptyIdlingDesc", vi: "Chọn \"Treo game\" từ Thư viện để tăng giờ chơi nhẹ nhàng mà không cần tải game.", en: "Click \"Idle Game\" on any title in your library to boost playtime effortlessly." },
    Entry { key: "games.emptyIdlingTitle", vi: "Hiện chưa có game nào đang treo", en: "No games are currently idling" },
    Entry { key: "games.emptyLibraryDesc", vi: "Hãy kiểm tra quyền riêng tư hồ sơ Steam hoặc cấu hình Steam Web API Key trong Cài đặt.", en: "Check your Steam profile game-details privacy or add a Steam Web API Key in Settings." },
    Entry { key: "games.emptyLibraryTitle", vi: "Chưa có trò chơi nào trong thư viện", en: "No games found in your library" },
    Entry { key: "games.emptySearchDesc", vi: "Thử từ khóa khác, tên viết tắt hoặc nhập trực tiếp mã AppID trên Steam.", en: "Try another title, acronym, or type a numeric Steam AppID directly." },
    Entry { key: "games.emptySearchTitle", vi: "Không tìm thấy kết quả phù hợp", en: "No matching games found" },
    Entry { key: "games.favoriteAdd", vi: "Đánh dấu yêu thích", en: "Add to Favorites" },
    Entry { key: "games.favoriteRemove", vi: "Bỏ khỏi yêu thích", en: "Remove from Favorites" },
    Entry { key: "games.filters.all", vi: "Tất cả", en: "All Games" },
    Entry { key: "games.filters.hasAchievements", vi: "Có thành tựu", en: "Has Achievements" },
    Entry { key: "games.filters.hasCards", vi: "Còn thẻ rơi", en: "Card Drops Left" },
    Entry { key: "games.filters.idling", vi: "Đang treo", en: "Idling Now" },
    Entry { key: "games.freeBannerAction", vi: "Nhận ngay", en: "Claim Now" },
    Entry { key: "games.freeBannerText", vi: "Đang có {{count}} sự kiện nhận Game / DLC miễn phí -100% trên Steam!", en: "Currently we have {{count}} of 100%-OFF Free-to-Keep Steam Giveaway event(s) live right now!" },
    Entry { key: "games.idleAll", vi: "Treo tất cả ({{count}})", en: "Idle All ({{count}})" },
    Entry { key: "games.idleStart", vi: "Treo game", en: "Idle Game" },
    Entry { key: "games.idleStop", vi: "Dừng treo", en: "Stop Idling" },
    Entry { key: "games.idlingBadge", vi: "Đang treo", en: "Idling" },
    Entry { key: "games.neverPlayed", vi: "Chưa từng chơi", en: "Never played" },
    Entry { key: "games.nextBatchIn", vi: "Đổi lô sau {{time}}", en: "Next batch in {{time}}" },
    Entry { key: "games.openSam", vi: "Quản lý thành tựu", en: "Achievements & Stats" },
    Entry { key: "games.pinDiscord", vi: "Hiển thị đang chơi game này trên Discord", en: "Show this game as active on Discord" },
    Entry { key: "games.playtimeHours", vi: "{{hours}} giờ", en: "{{hours}} hrs" },
    Entry { key: "games.playtimeMinutes", vi: "{{minutes}} phút", en: "{{minutes}} min" },
    Entry { key: "games.refreshLibrary", vi: "Đồng bộ lại thư viện", en: "Sync Library" },
    Entry { key: "games.rotateNow", vi: "Đổi lô kế tiếp", en: "Next Batch Now" },
    Entry { key: "games.rotatingBadge", vi: "Luân phiên", en: "In Rotation" },
    Entry { key: "games.searchPlaceholder", vi: "Tìm game có dấu hoặc không dấu, viết tắt hoặc AppID (VD: 730, wukong)...", en: "Search games by title, initials, typo-tolerant query, or AppID (e.g. 730)..." },
    Entry { key: "games.sortBy", vi: "Sắp xếp", en: "Sort by" },
    Entry { key: "games.sortOptions.achievements", vi: "Tiến độ thành tựu", en: "Achievement Progress" },
    Entry { key: "games.sortOptions.cards", vi: "Thẻ bài còn lại", en: "Card Drops Remaining" },
    Entry { key: "games.sortOptions.name", vi: "Tên A → Z", en: "Name A → Z" },
    Entry { key: "games.sortOptions.playtime", vi: "Giờ chơi nhiều nhất", en: "Most Playtime" },
    Entry { key: "games.sortOptions.recent", vi: "Chơi gần đây", en: "Recently Played" },
    Entry { key: "games.totalCount", vi: "{{count}} trò chơi", en: "{{count}} games" },
    Entry { key: "games.unpinDiscord", vi: "Tắt hiển thị game này trên Discord", en: "Stop pinning this game on Discord" },
    Entry { key: "nav.activeIdlingCount", vi: "Đang treo {{count}} game", en: "Idling {{count}} games" },
    Entry { key: "nav.autoIdle", vi: "Tự động treo", en: "Auto-Idle" },
    Entry { key: "nav.cardFarming", vi: "Cày thẻ bài", en: "Card Farming" },
    Entry { key: "nav.collapseSidebar", vi: "Thu gọn thanh điều hướng", en: "Collapse navigation sidebar" },
    Entry { key: "nav.expandSidebar", vi: "Mở rộng thanh điều hướng", en: "Expand navigation sidebar" },
    Entry { key: "nav.favorites", vi: "Yêu thích", en: "Favorites" },
    Entry { key: "nav.freeGames", vi: "Săn Game Free", en: "Free Games" },
    Entry { key: "nav.games", vi: "Thư viện Game", en: "Game Library" },
    Entry { key: "nav.idling", vi: "Đang treo", en: "Currently Idling" },
    Entry { key: "nav.quickSearch", vi: "Tìm kiếm nhanh", en: "Quick Search" },
    Entry { key: "nav.quickSearchShortcut", vi: "Ctrl+K", en: "Ctrl+K" },
    Entry { key: "nav.settings", vi: "Cài đặt", en: "Settings" },
    Entry { key: "nav.stopAllIdling", vi: "Dừng treo tất cả", en: "Stop All Idling" },
    Entry { key: "nav.timedUnlocker", vi: "Mở thành tựu hẹn giờ", en: "Timed Unlocker" },
    Entry { key: "persona.Away", vi: "Vắng mặt", en: "Away" },
    Entry { key: "persona.Busy", vi: "Bận", en: "Busy" },
    Entry { key: "persona.Invisible", vi: "Ẩn danh", en: "Invisible" },
    Entry { key: "persona.LookingToPlay", vi: "Muốn chơi cùng", en: "Looking to Play" },
    Entry { key: "persona.LookingToTrade", vi: "Muốn trao đổi", en: "Looking to Trade" },
    Entry { key: "persona.Online", vi: "Trực tuyến", en: "Online" },
    Entry { key: "persona.Snooze", vi: "Ngủ gật", en: "Snooze" },
    Entry { key: "persona.customStatusPlaceholder", vi: "Trạng thái tùy chỉnh...", en: "Custom status..." },
    Entry { key: "persona.label", vi: "Trạng thái Steam", en: "Steam Status" },
    Entry { key: "runners.autoIdle.clearAll", vi: "Bỏ chọn tất cả", en: "Clear Selection" },
    Entry { key: "runners.autoIdle.emptySelected", vi: "Chưa có trò chơi nào trong danh sách Tự động treo.", en: "No games configured in your Auto-Idle list yet." },
    Entry { key: "runners.autoIdle.enableLabel", vi: "Kích hoạt tự động treo khi khởi động & kết nối lại", en: "Automatically idle selected titles on sign-in & reconnect" },
    Entry { key: "runners.autoIdle.idleAllNow", vi: "Treo toàn bộ danh sách ngay", en: "Idle Entire List Now" },
    Entry { key: "runners.autoIdle.selectAll", vi: "Chọn tất cả ({{count}})", en: "Select All ({{count}})" },
    Entry { key: "runners.autoIdle.selectedCount", vi: "Đã chọn {{count}} trò chơi", en: "{{count}} games selected" },
    Entry { key: "runners.autoIdle.subtitle", vi: "Chọn không giới hạn số lượng trò chơi để Ultra Steam Manager tự động treo ngay khi đăng nhập (tự động luân phiên thông minh 32 game/lô nếu chọn trên 32 game).", en: "Select any number of games to automatically idle on sign-in (smart 32-game batch rotation activates automatically above 32 games)." },
    Entry { key: "runners.autoIdle.title", vi: "Tự động treo game", en: "Startup Auto-Idle" },
    Entry { key: "runners.cardFarmer.configureCookies", vi: "Mở cài đặt Cookie", en: "Configure Cookies" },
    Entry { key: "runners.cardFarmer.cookieWarningDesc", vi: "Để đọc chính xác số thẻ bài còn lại trên trang Huy hiệu (Badges), vui lòng điền sessionid và steamLoginSecure trong Cài đặt → Steam API & Cookie.", en: "To read remaining card drops from your Steam Badges page, configure sessionid and steamLoginSecure under Settings → Steam API & Cookies." },
    Entry { key: "runners.cardFarmer.cookieWarningTitle", vi: "Cần cấu hình Cookie Steam Community", en: "Steam Community Cookies Required" },
    Entry { key: "runners.cardFarmer.dropsLeft", vi: "Còn {{remaining}} / {{initial}} thẻ", en: "{{remaining}} / {{initial}} drops left" },
    Entry { key: "runners.cardFarmer.emptyQueue", vi: "Không còn trò chơi nào có lượt rơi thẻ bài chưa nhận.", en: "No eligible games with remaining card drops were found." },
    Entry { key: "runners.cardFarmer.metrics.activeGames", vi: "Đang cày", en: "Active Now" },
    Entry { key: "runners.cardFarmer.metrics.completedGames", vi: "Đã rơi hết thẻ", en: "Completed" },
    Entry { key: "runners.cardFarmer.metrics.droppedSession", vi: "Thẻ nhận phiên này", en: "Cards Dropped" },
    Entry { key: "runners.cardFarmer.metrics.nextCheck", vi: "Kiểm tra lại sau", en: "Next Check" },
    Entry { key: "runners.cardFarmer.metrics.queuedGames", vi: "Trong hàng đợi", en: "Queued" },
    Entry { key: "runners.cardFarmer.startButton", vi: "Bắt đầu cày thẻ", en: "Start Card Farming" },
    Entry { key: "runners.cardFarmer.stopButton", vi: "Dừng cày thẻ", en: "Stop Farming" },
    Entry { key: "runners.cardFarmer.subtitle", vi: "Tự động quét huy hiệu còn lượt rơi thẻ (Steam Trading Cards) và luân phiên treo tối ưu.", en: "Automatically detects games with remaining Steam Trading Card drops and rotates idling sessions." },
    Entry { key: "runners.cardFarmer.title", vi: "Cày thẻ bài Steam tự động", en: "Automated Steam Card Farmer" },
    Entry { key: "runners.timedUnlocker.addGamePlaceholder", vi: "Tìm game để thêm vào hàng đợi...", en: "Search library to enqueue games..." },
    Entry { key: "runners.timedUnlocker.clearQueue", vi: "Xóa hàng đợi", en: "Clear Queue" },
    Entry { key: "runners.timedUnlocker.emptyQueue", vi: "Hãy thêm ít nhất một trò chơi có thành tựu vào hàng đợi để bắt đầu.", en: "Enqueue at least one game with locked achievements to begin." },
    Entry { key: "runners.timedUnlocker.emptyRecent", vi: "Chưa có thành tựu nào được mở trong phiên này.", en: "No achievements unlocked in this session yet." },
    Entry { key: "runners.timedUnlocker.idleWhileUnlocking", vi: "Đồng thời treo trạng thái đang chơi game trong lúc mở thành tựu", en: "Simultaneously idle the active game while unlocking achievements" },
    Entry { key: "runners.timedUnlocker.intervalMaxLabel", vi: "Giãn cách tối đa (giây)", en: "Maximum Interval (sec)" },
    Entry { key: "runners.timedUnlocker.intervalMinLabel", vi: "Giãn cách tối thiểu (giây)", en: "Minimum Interval (sec)" },
    Entry { key: "runners.timedUnlocker.queueTitle", vi: "Danh sách game chờ mở thành tựu", en: "Timed Unlock Game Queue" },
    Entry { key: "runners.timedUnlocker.recentUnlocksTitle", vi: "Nhật ký mở khóa gần đây", en: "Recent Session Unlocks" },
    Entry { key: "runners.timedUnlocker.skipHidden", vi: "Bỏ qua các thành tựu ẩn (Hidden Achievements) theo cốt truyện", en: "Skip story-sensitive hidden achievements" },
    Entry { key: "runners.timedUnlocker.startButton", vi: "Chạy hẹn giờ mở khóa", en: "Start Timed Unlocker" },
    Entry { key: "runners.timedUnlocker.status.currentGame", vi: "Trò chơi hiện tại", en: "Active Title" },
    Entry { key: "runners.timedUnlocker.status.nextAchievement", vi: "Thành tựu kế tiếp", en: "Next Achievement" },
    Entry { key: "runners.timedUnlocker.status.nextUnlockIn", vi: "Mở tiếp theo sau", en: "Next Unlock In" },
    Entry { key: "runners.timedUnlocker.status.remainingTotal", vi: "Còn lại", en: "Remaining" },
    Entry { key: "runners.timedUnlocker.status.unlockedSession", vi: "Đã mở phiên này", en: "Unlocked This Session" },
    Entry { key: "runners.timedUnlocker.stopButton", vi: "Dừng hẹn giờ", en: "Stop Unlocker" },
    Entry { key: "runners.timedUnlocker.subtitle", vi: "Mở khóa lần lượt từng thành tựu theo khoảng thời gian ngẫu nhiên như đang chơi thực tế.", en: "Gradually unlocks achievements at randomized intervals to mirror organic gameplay progression." },
    Entry { key: "runners.timedUnlocker.title", vi: "Mở thành tựu hẹn giờ tự nhiên", en: "Timed Achievement Unlocker" },
    Entry { key: "sam.actions.commitChanges", vi: "Lưu lên Steam ({{count}})", en: "Commit to Steam ({{count}})" },
    Entry { key: "sam.actions.commitNow", vi: "Cập nhật lên Steam", en: "Save to Steam" },
    Entry { key: "sam.actions.lockAll", vi: "Khóa lại tất cả", en: "Lock All" },
    Entry { key: "sam.actions.lockSelected", vi: "Khóa mục đã chọn", en: "Lock Selected" },
    Entry { key: "sam.actions.resetPending", vi: "Hoàn tác thay đổi", en: "Discard Changes" },
    Entry { key: "sam.actions.unlockAll", vi: "Mở khóa tất cả", en: "Unlock All" },
    Entry { key: "sam.actions.unlockSelected", vi: "Mở mục đã chọn", en: "Unlock Selected" },
    Entry { key: "sam.confirm.cancel", vi: "Xem lại", en: "Review Again" },
    Entry { key: "sam.confirm.commitBody", vi: "Hệ thống sẽ đồng bộ {{count}} thay đổi thành tựu / chỉ số của \"{{game}}\" trực tiếp lên tài khoản Steam của bạn.", en: "This will synchronize {{count}} staged achievement / stat modifications for \"{{game}}\" directly to your Steam account." },
    Entry { key: "sam.confirm.commitTitle", vi: "Xác nhận ghi thay đổi lên Steam?", en: "Commit changes to Steam?" },
    Entry { key: "sam.confirm.lockAllBody", vi: "Bạn sắp đặt lại (khóa) toàn bộ thành tựu đã đạt được của \"{{game}}\". Hành động này sẽ xóa mốc thời gian mở khóa cũ khi lưu lên Steam.", en: "You are about to reset (relock) all unlocked achievements for \"{{game}}\". Original unlock timestamps will be cleared once committed." },
    Entry { key: "sam.confirm.lockAllTitle", vi: "Khóa lại toàn bộ thành tựu?", en: "Relock all achievements?" },
    Entry { key: "sam.confirm.proceed", vi: "Đồng ý thực hiện", en: "Confirm & Apply" },
    Entry { key: "sam.confirm.unlockAllBody", vi: "Bạn sắp đánh dấu mở khóa toàn bộ thành tựu khả dụng của \"{{game}}\". Các thành tựu do máy chủ bảo vệ sẽ được bỏ qua tự động.", en: "You are about to stage every client-writable achievement in \"{{game}}\" as unlocked. Server-protected items will be skipped automatically." },
    Entry { key: "sam.confirm.unlockAllTitle", vi: "Mở khóa toàn bộ thành tựu?", en: "Unlock all achievements?" },
    Entry { key: "sam.filters.all", vi: "Tất cả ({{count}})", en: "All ({{count}})" },
    Entry { key: "sam.filters.hidden", vi: "Thành tựu ẩn", en: "Hidden Only" },
    Entry { key: "sam.filters.locked", vi: "Chưa mở ({{count}})", en: "Locked ({{count}})" },
    Entry { key: "sam.filters.unlocked", vi: "Đã mở ({{count}})", en: "Unlocked ({{count}})" },
    Entry { key: "sam.globalPercent", vi: "{{percent}}% người chơi đạt được", en: "{{percent}}% of players unlocked" },
    Entry { key: "sam.hiddenBadge", vi: "Ẩn", en: "Hidden" },
    Entry { key: "sam.lockedState", vi: "Chưa mở khóa", en: "Locked" },
    Entry { key: "sam.pendingSummary", vi: "{{count}} thay đổi đang chờ lưu", en: "{{count}} pending changes" },
    Entry { key: "sam.progressSummary", vi: "Đã đạt {{unlocked}} / {{total}} thành tựu ({{percent}}%)", en: "{{unlocked}} / {{total}} achievements unlocked ({{percent}}%)" },
    Entry { key: "sam.protectedBadge", vi: "Máy chủ bảo vệ", en: "Server-Protected" },
    Entry { key: "sam.protectedTooltip", vi: "Thành tựu này được kiểm tra từ máy chủ game (Server-Side), không thể ghi đè từ máy khách.", en: "This achievement is validated by a trusted game server and cannot be modified client-side." },
    Entry { key: "sam.rarity.common", vi: "Phổ biến", en: "Common" },
    Entry { key: "sam.rarity.epic", vi: "Sử thi", en: "Epic" },
    Entry { key: "sam.rarity.label", vi: "Độ hiếm", en: "Rarity" },
    Entry { key: "sam.rarity.legendary", vi: "Huyền thoại", en: "Legendary" },
    Entry { key: "sam.rarity.rare", vi: "Hiếm", en: "Rare" },
    Entry { key: "sam.rarity.uncommon", vi: "Ít gặp", en: "Uncommon" },
    Entry { key: "sam.searchPlaceholder", vi: "Tìm thành tựu theo tên, mô tả hoặc mã định danh...", en: "Filter achievements by name, description, or internal ID..." },
    Entry { key: "sam.sortOptions.default", vi: "Thứ tự mặc định", en: "Default Order" },
    Entry { key: "sam.sortOptions.lockedFirst", vi: "Chưa mở lên đầu", en: "Locked First" },
    Entry { key: "sam.sortOptions.name", vi: "Tên A → Z", en: "Name A → Z" },
    Entry { key: "sam.sortOptions.rarityAsc", vi: "Hiếm nhất trước", en: "Rarest First" },
    Entry { key: "sam.sortOptions.rarityDesc", vi: "Phổ biến nhất trước", en: "Most Common First" },
    Entry { key: "sam.sortOptions.unlockedFirst", vi: "Đã mở lên đầu", en: "Unlocked First" },
    Entry { key: "sam.source.local_schema", vi: "Schema Steam Client cục bộ", en: "Local Steam Client Schema" },
    Entry { key: "sam.source.steamkit_cm", vi: "Đồng bộ trực tiếp Steam CM", en: "Direct Steam CM Sync" },
    Entry { key: "sam.source.web_api", vi: "Steam Web API", en: "Steam Web API" },
    Entry { key: "sam.stats.empty", vi: "Trò chơi này không công bố chỉ số thống kê (Steam Stats) nào có thể chỉnh sửa.", en: "This title does not expose editable client-writable Steam statistics." },
    Entry { key: "sam.stats.idColumn", vi: "Mã chỉ số", en: "Stat ID" },
    Entry { key: "sam.stats.incrementOnly", vi: "Chỉ cho phép tăng", en: "Increment-Only" },
    Entry { key: "sam.stats.nameColumn", vi: "Tên hiển thị", en: "Display Name" },
    Entry { key: "sam.stats.protected", vi: "Được bảo vệ", en: "Protected" },
    Entry { key: "sam.stats.saveStats", vi: "Lưu chỉ số thống kê", en: "Commit Statistics" },
    Entry { key: "sam.stats.typeColumn", vi: "Kiểu dữ liệu", en: "Type" },
    Entry { key: "sam.stats.valueColumn", vi: "Giá trị hiện tại", en: "Current Value" },
    Entry { key: "sam.subtitle", vi: "Mở khóa, khóa lại thành tựu và chỉnh sửa chỉ số thống kê thời gian thực (SAM)", en: "Unlock, relock achievements, and edit real-time Steam statistics (SAM)" },
    Entry { key: "sam.tabs.achievements", vi: "Quản lý thành tựu", en: "Achievements" },
    Entry { key: "sam.tabs.stats", vi: "Thống kê", en: "Statistics" },
    Entry { key: "sam.title", vi: "Quản lý thành tựu", en: "Achievement Manager" },
    Entry { key: "sam.toasts.commitError", vi: "Không thể lưu thay đổi SAM lên Steam.", en: "Failed to commit SAM changes to Steam." },
    Entry { key: "sam.toasts.committed", vi: "Đã đồng bộ thành tựu & thống kê lên Steam thành công!", en: "Achievements & statistics synchronized with Steam!" },
    Entry { key: "sam.toasts.loadError", vi: "Không thể tải dữ liệu SAM cho trò chơi này.", en: "Unable to load SAM schema for this title." },
    Entry { key: "sam.unlockedAt", vi: "Mở lúc {{date}}", en: "Unlocked {{date}}" },
    Entry { key: "settings.about.author", vi: "Thiết kế & Phát triển bởi @uziii2208", en: "Architected & Crafted by @uziii2208" },
    Entry { key: "settings.about.description", vi: "Ultra Steam Manager là bộ công cụ quản lý Steam thế hệ mới dành cho cộng đồng game thủ Việt Nam và quốc tế: kết hợp kiến trúc C# .NET 10 siêu nhẹ với giao diện Obsidian Glassmorphism, WebGL1 Shader, Săn Game Free & Discord Rich Presence.", en: "Ultra Steam Manager pairs a high-efficiency .NET 10 C# Steam engine with a deep obsidian glassmorphism & 30fps WebGL1 interface, Free Game Radar, and Discord Rich Presence." },
    Entry { key: "settings.about.licenseBadge", vi: "MIT License • Copyright (c) 2026 @uziii2208", en: "MIT License • Copyright (c) 2026 @uziii2208" },
    Entry { key: "settings.about.pillars.0", vi: "Miễn phí 100% trọn đời - Không gói trả phí, không quảng cáo, không giới hạn.", en: "100% Free Forever - Zero paywalls, zero license checks, zero locked themes." },
    Entry { key: "settings.about.pillars.1", vi: "Việt hóa bản địa tự nhiên, tìm kiếm thông minh không dấu & chịu lỗi chính tả.", en: "Native Vietnamese-first UX with diacritic-insensitive & typo-tolerant search." },
    Entry { key: "settings.about.pillars.2", vi: "Hiệu năng tối ưu: WebGL1 30fps tự động nghỉ khi ẩn cửa sổ, tiêu thụ cực ít RAM & CPU.", en: "Featherweight resource footprint: auto-pausing 30fps WebGL1 ambient canvas." },
    Entry { key: "settings.about.title", vi: "Về Ultra Steam Manager", en: "About Ultra Steam Manager" },
    Entry { key: "settings.appearance.animatedThemesTitle", vi: "Giao diện hiệu ứng Shader WebGL1 (10 chủ đề đặc trưng)", en: "Animated WebGL1 Signature Themes (10 Shaders)" },
    Entry { key: "settings.appearance.clearBgButton", vi: "Xóa ảnh nền riêng", en: "Clear Wallpaper" },
    Entry { key: "settings.appearance.colorThemesTitle", vi: "Giao diện màu tĩnh (8 chủ đề)", en: "Static Color Themes (8 Presets)" },
    Entry { key: "settings.appearance.customBgDesc", vi: "Tải ảnh nền riêng từ máy tính (tự động tối ưu WebP nhẹ RAM, tạm nghỉ WebGL để tiết kiệm GPU).", en: "Upload your own wallpaper (auto-compressed to WebP; pauses WebGL shaders to save GPU cycles)." },
    Entry { key: "settings.appearance.customBgTitle", vi: "Hình nền tùy chỉnh", en: "Custom Background Image" },
    Entry { key: "settings.appearance.fontDesc", vi: "Thay đổi tức thì toàn bộ kiểu chữ hiển thị mà không cần khởi động lại.", en: "Applies live across the entire interface with zero restart required." },
    Entry { key: "settings.appearance.fontTitle", vi: "Phông chữ giao diện (Hỗ trợ đầy đủ dấu Tiếng Việt)", en: "Interface Font Family (Full Vietnamese Diacritic Support)" },
    Entry { key: "settings.appearance.fpsBalanced", vi: "30 FPS (Cân bằng)", en: "30 FPS (Balanced)" },
    Entry { key: "settings.appearance.fpsEco", vi: "24 FPS (Eco)", en: "24 FPS (Eco)" },
    Entry { key: "settings.appearance.fpsLabel", vi: "Tốc độ khung hình", en: "Frame Rate" },
    Entry { key: "settings.appearance.fpsUltra", vi: "60 FPS (Siêu mượt)", en: "60 FPS (Ultra)" },
    Entry { key: "settings.appearance.freeBanner", vi: "Toàn bộ 18 giao diện, 10 hiệu ứng WebGL1 Shader và 9 phông chữ đều miễn phí 100%!", en: "All 18 themes, 10 signature WebGL1 shaders, and 9 fonts are 100% free & unlocked!" },
    Entry { key: "settings.appearance.intensityLabel", vi: "Cường độ hiệu ứng", en: "Effect Intensity" },
    Entry { key: "settings.appearance.mouseParallaxLabel", vi: "Tương tác chuột (Parallax)", en: "Mouse Parallax" },
    Entry { key: "settings.appearance.previewCursorHint", vi: "Di chuột để tương tác chiều sâu 3D", en: "Move cursor for live parallax response" },
    Entry { key: "settings.appearance.previewStageBadge", vi: "Sân khấu Shader WebGL trực tiếp", en: "Live WebGL Shader Preview Stage" },
    Entry { key: "settings.appearance.uploadBgButton", vi: "Chọn ảnh từ máy", en: "Choose Image" },
    Entry { key: "settings.faq.items.0.a", vi: "Ứng dụng không can thiệp bộ nhớ trò chơi, không nạp DLL vào tiến trình game chống gian lận. Tuy nhiên, để an toàn tuyệt đối, bạn không nên treo hoặc chỉnh thống kê của các game bảo vệ VAC (như CS2, Dota 2, TF2, Rust) trong lúc đang mở một trận đấu trực tuyến có VAC.", en: "Yes - Ultra Steam Manager never injects DLLs into game binaries or modifies game memory. As standard best practice, avoid idling or editing stats of VAC-secured multiplayer games while actively connected to a VAC-secured server." },
    Entry { key: "settings.faq.items.0.q", vi: "Treo game và mở khóa thành tựu (SAM) bằng Ultra Steam Manager có an toàn cho VAC không?", en: "Is Ultra Steam Manager safe regarding VAC (Valve Anti-Cheat)?" },
    Entry { key: "settings.faq.items.1.a", vi: "Không giới hạn! Bạn có thể bấm \"Treo tất cả\" cho hàng trăm hay hàng nghìn game. Khi vượt quá ngưỡng 32 slot đồng thời của máy chủ Valve, Ultra Steam Manager tự động kích hoạt chế độ Luân phiên lô thông minh (32 game / lô) để mọi trò chơi đều được cộng giờ chơi.", en: "Unlimited! Click \"Idle All\" on hundreds or thousands of titles. Above Valve’s 32 concurrent slot ceiling, Ultra Steam Manager automatically enables Smart 32-Slot Batch Rotation so every game accumulates hours." },
    Entry { key: "settings.faq.items.1.q", vi: "Ultra Steam Manager có giới hạn chỉ treo được 32 game không?", en: "Is Ultra Steam Manager capped at 32 games?" },
    Entry { key: "settings.faq.items.2.a", vi: "\"Steam trên máy\" giúp đọc nhanh thư viện cục bộ. Để treo game 24/7, mở khóa thành tựu (SAM) trực tiếp lên máy chủ Valve và nhận game Free 1 chạm ngay cả khi tắt Steam Client, hãy đăng nhập qua Quét mã QR hoặc Tài khoản & Mật khẩu.", en: "\"Local Steam Client\" attaches to your already-running desktop Steam process with zero login friction, whereas QR / Credentials connects directly via SteamKit2 so you can idle 24/7 even without Steam installed." },
    Entry { key: "settings.faq.items.2.q", vi: "Sự khác biệt giữa đăng nhập \"Steam trên máy\" và \"Quét mã QR / Tài khoản\"?", en: "What is the difference between \"Local Steam Client\" and \"QR / Credentials\" mode?" },
    Entry { key: "settings.faq.items.3.a", vi: "Một số nhà phát triển đặt quyền cấp phát thành tựu ở phía máy chủ riêng của họ (`ONLY_TRUSTED` / Server-Validated). Theo thiết kế bảo mật của Steam, không công cụ phía máy khách nào có thể ghi đè các thành tựu này.", en: "Certain games mark achievements as server-trusted (`ONLY_TRUSTED`). By Steam platform design, only the game developer’s dedicated backend server can grant them." },
    Entry { key: "settings.faq.items.3.q", vi: "Tại sao một số thành tựu có nhãn \"Máy chủ bảo vệ\" không thể mở khóa?", en: "Why are some achievements marked \"Server-Protected\"?" },
    Entry { key: "settings.faq.items.4.a", vi: "Hoàn toàn KHÔNG! Dự án (Open Beta Version) được phát triển bởi @uziii2208 (github.com/uziii2208) theo giấy phép mã nguồn mở MIT - 100% tính năng, 18 giao diện và toàn bộ phông chữ đều mở sẵn miễn phí trọn đời.", en: "Zero! Built by @uziii2208 (github.com/uziii2208) as an Open Beta Version under the MIT License - every feature, WebGL shader theme, and font is 100% free forever." },
    Entry { key: "settings.faq.items.4.q", vi: "Ultra Steam Manager có thu phí hay khóa giao diện VIP nào không?", en: "Are there any paid tiers, subscriptions, or locked themes?" },
    Entry { key: "settings.faq.title", vi: "Câu hỏi thường gặp (FAQ)", en: "Frequently Asked Questions" },
    Entry { key: "settings.general.antiAwayDesc", vi: "Giữ trạng thái Trực tuyến ổn định trên Steam khi bạn treo máy.", en: "Keep your Steam persona state steady while idling unattended." },
    Entry { key: "settings.general.antiAwayLabel", vi: "Chống tự chuyển sang Vắng mặt (Anti-Away)", en: "Prevent Auto-Away Status (Anti-Away)" },
    Entry { key: "settings.general.cardStyleBanner", vi: "Ảnh ngang (Header)", en: "Horizontal Header Banner" },
    Entry { key: "settings.general.cardStyleCover", vi: "Ảnh bìa dọc (Poster)", en: "Vertical Cover Poster" },
    Entry { key: "settings.general.cardStyleDesc", vi: "Chọn hiển thị bìa dọc (600×900) hoặc ảnh ngang truyền thống (460×215).", en: "Choose vertical box-art posters (600×900) or classic wide banners (460×215)." },
    Entry { key: "settings.general.cardStyleLabel", vi: "Kiểu thẻ game trong thư viện", en: "Library Card Layout" },
    Entry { key: "settings.general.closeToTrayDesc", vi: "Giúp tiến trình treo game & cày thẻ tiếp tục chạy ngầm siêu nhẹ.", en: "Keep background idling and card farming active with near-zero resource usage." },
    Entry { key: "settings.general.closeToTrayLabel", vi: "Thu xuống khay hệ thống (System Tray) khi bấm Đóng", en: "Minimize to System Tray on Close" },
    Entry { key: "settings.general.disableTooltipsDesc", vi: "Ẩn các khung gợi ý nhanh khi di chuột qua nút điều khiển.", en: "Hide floating hint popovers across buttons and icons." },
    Entry { key: "settings.general.disableTooltipsLabel", vi: "Tắt chú thích nổi (Tooltips)", en: "Disable Hover Tooltips" },
    Entry { key: "settings.general.languageDesc", vi: "Hỗ trợ đầy đủ Tiếng Việt chuẩn dấu và Tiếng Anh.", en: "Switch instantaneously between Vietnamese (default) and English." },
    Entry { key: "settings.general.languageLabel", vi: "Ngôn ngữ hiển thị", en: "Display Language" },
    Entry { key: "settings.general.startMinimizedDesc", vi: "Mở ứng dụng trực tiếp dưới khay hệ thống không làm phiền màn hình.", en: "Start silently in the Windows system tray without popping up on boot." },
    Entry { key: "settings.general.startMinimizedLabel", vi: "Khởi động thu nhỏ ở chế độ nền", en: "Launch Minimized in Tray" },
    Entry { key: "settings.steamApi.clearButton", vi: "Xóa khóa & Cookie", en: "Clear Credentials" },
    Entry { key: "settings.steamApi.cookiesDesc", vi: "Dùng để đọc trang Huy hiệu (Badges) cá nhân của bạn khi tính số lượt rơi thẻ bài còn lại. Chỉ lưu mã hóa cục bộ trên máy tính này.", en: "Used strictly locally to inspect your Steam Badges page for remaining card drops. Stored locally on your PC." },
    Entry { key: "settings.steamApi.cookiesTitle", vi: "Cookie phiên Steam Community (Dành cho Cày thẻ bài)", en: "Steam Community Session Cookies (For Card Farming)" },
    Entry { key: "settings.steamApi.loginSecureLabel", vi: "Cookie steamLoginSecure", en: "steamLoginSecure Cookie" },
    Entry { key: "settings.steamApi.loginSecurePlaceholder", vi: "Nhập giá trị steamLoginSecure...", en: "Enter steamLoginSecure value..." },
    Entry { key: "settings.steamApi.saveButton", vi: "Lưu cấu hình API & Cookie", en: "Save API & Cookies" },
    Entry { key: "settings.steamApi.sessionIdLabel", vi: "Cookie sessionid", en: "sessionid Cookie" },
    Entry { key: "settings.steamApi.sessionIdPlaceholder", vi: "Nhập giá trị sessionid...", en: "Enter sessionid value..." },
    Entry { key: "settings.steamApi.webApiDesc", vi: "Giúp tải danh sách game và tỷ lệ phần trăm thành tựu toàn cầu nhanh hơn ngay cả khi hồ sơ đặt riêng tư. Lấy miễn phí tại steamcommunity.com/dev/apikey.", en: "Accelerates library syncing and global achievement rarity percentages even on private profiles. Obtain free at steamcommunity.com/dev/apikey." },
    Entry { key: "settings.steamApi.webApiPlaceholder", vi: "Nhập khóa Steam Web API 32 ký tự...", en: "Paste 32-character Steam Web API Key..." },
    Entry { key: "settings.steamApi.webApiTitle", vi: "Steam Web API Key (Tùy chọn)", en: "Steam Web API Key (Optional)" },
    Entry { key: "settings.subtitle", vi: "Cá nhân hóa giao diện, phông chữ, Discord Rich Presence và kết nối Steam API", en: "Customize themes, WebGL1 shaders, Discord Rich Presence, and Steam API credentials" },
    Entry { key: "settings.tabs.about", vi: "Giới thiệu", en: "About" },
    Entry { key: "settings.tabs.appearance", vi: "Giao diện & Phông chữ", en: "Themes & Fonts" },
    Entry { key: "settings.tabs.discord", vi: "Discord RPC", en: "Discord RPC" },
    Entry { key: "settings.tabs.faq", vi: "Hỏi đáp (FAQ)", en: "FAQ" },
    Entry { key: "settings.tabs.general", vi: "Chung", en: "General" },
    Entry { key: "settings.tabs.steamApi", vi: "Steam API & Cookie", en: "Steam API & Cookies" },
    Entry { key: "settings.title", vi: "Cài đặt hệ thống", en: "Application Settings" },
    Entry { key: "signIn.credentials.passwordLabel", vi: "Mật khẩu", en: "Password" },
    Entry { key: "signIn.credentials.passwordPlaceholder", vi: "Nhập mật khẩu Steam...", en: "Enter your Steam password..." },
    Entry { key: "signIn.credentials.rememberLabel", vi: "Ghi nhớ phiên đăng nhập an toàn trên thiết bị này", en: "Securely remember session token on this machine" },
    Entry { key: "signIn.credentials.submitButton", vi: "Đăng nhập Steam", en: "Sign In to Steam" },
    Entry { key: "signIn.credentials.submitting", vi: "Đang xác thực với Steam...", en: "Authenticating with Steam..." },
    Entry { key: "signIn.credentials.usernameLabel", vi: "Tên tài khoản Steam", en: "Steam Account Name" },
    Entry { key: "signIn.credentials.usernamePlaceholder", vi: "Nhập tên đăng nhập (username)...", en: "Enter your Steam username..." },
    Entry { key: "signIn.guard.cancelButton", vi: "Quay lại đăng nhập", en: "Back to Sign-In" },
    Entry { key: "signIn.guard.codePlaceholder", vi: "VD: 8K4X9", en: "e.g. 8K4X9" },
    Entry { key: "signIn.guard.deviceCodeDesc", vi: "Nhập mã Steam Guard 5 ký tự từ ứng dụng Steam Mobile trên điện thoại của bạn.", en: "Enter the 5-character Steam Guard code from your Steam Mobile authenticator." },
    Entry { key: "signIn.guard.deviceConfirmDesc", vi: "Hãy mở ứng dụng Steam Mobile và bấm Chấp nhận yêu cầu đăng nhập trên điện thoại.", en: "Open the Steam Mobile app on your phone and approve the sign-in confirmation." },
    Entry { key: "signIn.guard.emailCodeDesc", vi: "Nhập mã xác thực 5 ký tự vừa được gửi tới email đăng ký Steam của bạn.", en: "Enter the 5-character verification code sent to your registered email address." },
    Entry { key: "signIn.guard.hintLabel", vi: "Gợi ý email / thiết bị: {{hint}}", en: "Account / email hint: {{hint}}" },
    Entry { key: "signIn.guard.submitButton", vi: "Xác nhận mã Guard", en: "Verify Guard Code" },
    Entry { key: "signIn.guard.title", vi: "Xác thực bảo mật Steam Guard", en: "Steam Guard Verification" },
    Entry { key: "signIn.heroCaption", vi: "Nền tảng quản lý Steam hiện đại, nhẹ, mượt và hoàn toàn miễn phí - phát triển bởi @uziii2208.", en: "A sleek, lightweight, and 100% free Steam management suite - crafted by @uziii2208." },
    Entry { key: "signIn.heroList.0", vi: "TREO GAME", en: "IDLE GAMES" },
    Entry { key: "signIn.heroList.1", vi: "CÀY THẺ", en: "FARM CARDS" },
    Entry { key: "signIn.heroList.2", vi: "MỞ KHÓA", en: "UNLOCK SAM" },
    Entry { key: "signIn.heroList.3", vi: "QUẢN LÝ", en: "MANAGE" },
    Entry { key: "signIn.heroWords.cards", vi: "CÀY THẺ", en: "FARM CARDS" },
    Entry { key: "signIn.heroWords.idle", vi: "TREO GAME", en: "IDLE GAMES" },
    Entry { key: "signIn.heroWords.manage", vi: "QUẢN LÝ", en: "MANAGE" },
    Entry { key: "signIn.heroWords.unlock", vi: "MỞ KHÓA", en: "UNLOCK SAM" },
    Entry { key: "signIn.local.connectButton", vi: "Kết nối ngay", en: "Connect Session" },
    Entry { key: "signIn.local.emptyAccounts", vi: "Chưa tìm thấy tài khoản Steam nào đăng nhập trên máy này.", en: "No logged-in Steam accounts were found on this computer." },
    Entry { key: "signIn.local.mostRecent", vi: "Gần đây nhất", en: "Most Recent" },
    Entry { key: "signIn.local.refreshAccounts", vi: "Quét lại tài khoản", en: "Rescan Accounts" },
    Entry { key: "signIn.local.steamNotInstalled", vi: "Không tìm thấy bản cài đặt Steam trên hệ thống", en: "No Steam installation detected on this machine" },
    Entry { key: "signIn.local.steamNotRunning", vi: "Steam Client chưa mở - hãy khởi động Steam để dùng chế độ này", en: "Steam Client is not running - launch Steam to use this mode" },
    Entry { key: "signIn.local.steamRunning", vi: "Đã phát hiện Steam Client đang chạy", en: "Running Steam Client detected" },
    Entry { key: "signIn.local.subtitle", vi: "Sử dụng trực tiếp phiên Steam trên máy tính mà không cần nhập lại mật khẩu hay Steam Guard.", en: "Reuse your active desktop Steam session without re-entering passwords or Steam Guard codes." },
    Entry { key: "signIn.local.title", vi: "Kết nối qua Steam Client đang mở", en: "Attach to Running Steam Client" },
    Entry { key: "signIn.qr.approved", vi: "Đã xác thực thành công! Đang tải hồ sơ...", en: "Authenticated! Loading your profile..." },
    Entry { key: "signIn.qr.expired", vi: "Mã QR đã hết hạn để đảm bảo an toàn.", en: "QR challenge expired for security." },
    Entry { key: "signIn.qr.regenerate", vi: "Tạo mã QR mới", en: "Generate New QR" },
    Entry { key: "signIn.qr.scanned", vi: "Đã quét! Vui lòng bấm Xác nhận trên điện thoại của bạn...", en: "QR scanned! Please approve the login prompt on your phone..." },
    Entry { key: "signIn.qr.subtitle", vi: "Mở ứng dụng Steam trên điện thoại, vào mục Steam Guard và quét mã QR bên dưới.", en: "Open the Steam Mobile app on your phone, tap Steam Guard, and scan the QR code below." },
    Entry { key: "signIn.qr.title", vi: "Đăng nhập nhanh bằng Steam Mobile", en: "Quick Sign-In with Steam Mobile" },
    Entry { key: "signIn.qr.waiting", vi: "Đang chờ quét mã QR...", en: "Waiting for QR scan..." },
    Entry { key: "signIn.savedAccounts.remove", vi: "Xóa phiên đã lưu", en: "Remove Saved Session" },
    Entry { key: "signIn.savedAccounts.signOut", vi: "Đăng xuất", en: "Sign Out" },
    Entry { key: "signIn.savedAccounts.switch", vi: "Chuyển tài khoản", en: "Switch Account" },
    Entry { key: "signIn.savedAccounts.title", vi: "Phiên đã lưu gần đây", en: "Saved Sessions" },
    Entry { key: "signIn.securityNote", vi: "Thông tin xác thực chỉ lưu cục bộ trên máy bạn, kết nối trực tiếp tới Steam CM qua giao thức mã hóa của Valve.", en: "Credentials remain strictly on your device and authenticate directly with Steam CM servers over encrypted Valve channels." },
    Entry { key: "signIn.subtitle", vi: "Chọn phương thức kết nối an toàn trực tiếp tới máy chủ Valve hoặc Steam trên máy.", en: "Connect directly to Valve servers via SteamKit2 or attach to your local Steam Client." },
    Entry { key: "signIn.tabs.credentials", vi: "Tài khoản & Mật khẩu", en: "Credentials" },
    Entry { key: "signIn.tabs.local", vi: "Steam trên máy", en: "Local Steam Client" },
    Entry { key: "signIn.tabs.qr", vi: "Quét mã QR", en: "QR Code" },
    Entry { key: "signIn.title", vi: "Đăng nhập Steam", en: "Sign in to Steam" },
    Entry { key: "toasts.batchRotated", vi: "Đã chuyển sang lô treo game {{index}}/{{total}}.", en: "Switched to idling batch {{index}}/{{total}}." },
    Entry { key: "toasts.discordPinned", vi: "Đã phát hoạt động đang chơi \"{{name}}\" lên Discord!", en: "Now showcasing \"{{name}}\" on Discord!" },
    Entry { key: "toasts.discordUnpinned", vi: "Đã tắt ghim trò chơi cố định trên Discord.", en: "Cleared pinned game on Discord." },
    Entry { key: "toasts.engineOfflineDesc", vi: "Đang hiển thị chế độ giao diện - hãy chạy UziiiSteamManager backend để kết nối Steam.", en: "Running in UI preview mode - start the UltraSteamManager backend to connect to Steam." },
    Entry { key: "toasts.engineOfflineTitle", vi: "Engine cục bộ chưa phản hồi", en: "Local Engine Unreachable" },
    Entry { key: "toasts.favoriteAdded", vi: "Đã thêm vào danh sách Yêu thích.", en: "Added to Favorites." },
    Entry { key: "toasts.favoriteRemoved", vi: "Đã gỡ khỏi danh sách Yêu thích.", en: "Removed from Favorites." },
    Entry { key: "toasts.idleStarted", vi: "Đã bắt đầu treo {{name}}.", en: "Started idling {{name}}." },
    Entry { key: "toasts.idleStartedAll", vi: "Đã bắt đầu treo toàn bộ {{count}} trò chơi!", en: "Started idling all {{count}} games!" },
    Entry { key: "toasts.idleStopped", vi: "Đã dừng treo {{name}}.", en: "Stopped idling {{name}}." },
    Entry { key: "toasts.idleStoppedAll", vi: "Đã dừng treo toàn bộ trò chơi.", en: "Stopped all active idling sessions." },
    Entry { key: "toasts.preferencesSaved", vi: "Đã cập nhật tùy chọn cài đặt.", en: "Preferences saved." },
    Entry { key: "toasts.trayUnavailableDesc", vi: "Không bật được biểu tượng khay trên môi trường này — cửa sổ sẽ thu nhỏ thay vì ẩn hẳn.", en: "Could not create the tray icon in this desktop session — the window will minimize instead of hiding." },
    Entry { key: "toasts.trayUnavailableTitle", vi: "Không khả dụng khay hệ thống", en: "System tray unavailable" },
    Entry { key: "window.close", vi: "Đóng cửa sổ", en: "Close window" },
    Entry { key: "window.engineOffline", vi: "Chưa kết nối được Engine C# cục bộ", en: "Local C# Engine unreachable" },
    Entry { key: "window.engineOnline", vi: "Engine C# sẵn sàng", en: "C# Engine connected" },
    Entry { key: "window.engineReconnecting", vi: "Đang kết nối tới Ultra Steam Engine...", en: "Connecting to Ultra Steam Engine..." },
    Entry { key: "window.maximize", vi: "Phóng to / Khôi phục cửa sổ", en: "Maximize / Restore window" },
    Entry { key: "window.minimize", vi: "Thu nhỏ xuống thanh tác vụ", en: "Minimize window" },
];

static KEYS: &[&str] = &[
    "brand.author",
    "brand.authorHandle",
    "brand.freeForever",
    "brand.license",
    "brand.name",
    "brand.tagline",
    "common.active",
    "common.all",
    "common.back",
    "common.cancel",
    "common.clear",
    "common.close",
    "common.confirm",
    "common.copied",
    "common.copy",
    "common.disabled",
    "common.enabled",
    "common.free",
    "common.loading",
    "common.none",
    "common.offline",
    "common.online",
    "common.processing",
    "common.refresh",
    "common.reset",
    "common.retry",
    "common.save",
    "common.saved",
    "common.search",
    "common.selected",
    "common.showMore",
    "common.stopped",
    "discord.clientIdDesc",
    "discord.clientIdLabel",
    "discord.clientIdPlaceholder",
    "discord.customStateLabel",
    "discord.customStatePlaceholder",
    "discord.enableDesc",
    "discord.enableLabel",
    "discord.modeAuto",
    "discord.modeCustom",
    "discord.modeLabel",
    "discord.openDevPortal",
    "discord.pickGameLabel",
    "discord.pickGamePlaceholder",
    "discord.saveButton",
    "discord.showButtonLabel",
    "discord.subtitle",
    "discord.tabTitle",
    "discord.title",
    "freeGames.claimButton",
    "freeGames.claimingButton",
    "freeGames.endsAtLabel",
    "freeGames.freeBadge",
    "freeGames.giveawaysEmpty",
    "freeGames.giveawaysTitle",
    "freeGames.openStoreButton",
    "freeGames.refreshButton",
    "freeGames.subtitle",
    "freeGames.title",
    "freeGames.trendingTitle",
    "games.autoIdleAdd",
    "games.autoIdleRemove",
    "games.batchInfo",
    "games.cardsRemaining",
    "games.emptyFavoritesDesc",
    "games.emptyFavoritesTitle",
    "games.emptyIdlingDesc",
    "games.emptyIdlingTitle",
    "games.emptyLibraryDesc",
    "games.emptyLibraryTitle",
    "games.emptySearchDesc",
    "games.emptySearchTitle",
    "games.favoriteAdd",
    "games.favoriteRemove",
    "games.filters.all",
    "games.filters.hasAchievements",
    "games.filters.hasCards",
    "games.filters.idling",
    "games.freeBannerAction",
    "games.freeBannerText",
    "games.idleAll",
    "games.idleStart",
    "games.idleStop",
    "games.idlingBadge",
    "games.neverPlayed",
    "games.nextBatchIn",
    "games.openSam",
    "games.pinDiscord",
    "games.playtimeHours",
    "games.playtimeMinutes",
    "games.refreshLibrary",
    "games.rotateNow",
    "games.rotatingBadge",
    "games.searchPlaceholder",
    "games.sortBy",
    "games.sortOptions.achievements",
    "games.sortOptions.cards",
    "games.sortOptions.name",
    "games.sortOptions.playtime",
    "games.sortOptions.recent",
    "games.totalCount",
    "games.unpinDiscord",
    "nav.activeIdlingCount",
    "nav.autoIdle",
    "nav.cardFarming",
    "nav.collapseSidebar",
    "nav.expandSidebar",
    "nav.favorites",
    "nav.freeGames",
    "nav.games",
    "nav.idling",
    "nav.quickSearch",
    "nav.quickSearchShortcut",
    "nav.settings",
    "nav.stopAllIdling",
    "nav.timedUnlocker",
    "persona.Away",
    "persona.Busy",
    "persona.Invisible",
    "persona.LookingToPlay",
    "persona.LookingToTrade",
    "persona.Online",
    "persona.Snooze",
    "persona.customStatusPlaceholder",
    "persona.label",
    "runners.autoIdle.clearAll",
    "runners.autoIdle.emptySelected",
    "runners.autoIdle.enableLabel",
    "runners.autoIdle.idleAllNow",
    "runners.autoIdle.selectAll",
    "runners.autoIdle.selectedCount",
    "runners.autoIdle.subtitle",
    "runners.autoIdle.title",
    "runners.cardFarmer.configureCookies",
    "runners.cardFarmer.cookieWarningDesc",
    "runners.cardFarmer.cookieWarningTitle",
    "runners.cardFarmer.dropsLeft",
    "runners.cardFarmer.emptyQueue",
    "runners.cardFarmer.metrics.activeGames",
    "runners.cardFarmer.metrics.completedGames",
    "runners.cardFarmer.metrics.droppedSession",
    "runners.cardFarmer.metrics.nextCheck",
    "runners.cardFarmer.metrics.queuedGames",
    "runners.cardFarmer.startButton",
    "runners.cardFarmer.stopButton",
    "runners.cardFarmer.subtitle",
    "runners.cardFarmer.title",
    "runners.timedUnlocker.addGamePlaceholder",
    "runners.timedUnlocker.clearQueue",
    "runners.timedUnlocker.emptyQueue",
    "runners.timedUnlocker.emptyRecent",
    "runners.timedUnlocker.idleWhileUnlocking",
    "runners.timedUnlocker.intervalMaxLabel",
    "runners.timedUnlocker.intervalMinLabel",
    "runners.timedUnlocker.queueTitle",
    "runners.timedUnlocker.recentUnlocksTitle",
    "runners.timedUnlocker.skipHidden",
    "runners.timedUnlocker.startButton",
    "runners.timedUnlocker.status.currentGame",
    "runners.timedUnlocker.status.nextAchievement",
    "runners.timedUnlocker.status.nextUnlockIn",
    "runners.timedUnlocker.status.remainingTotal",
    "runners.timedUnlocker.status.unlockedSession",
    "runners.timedUnlocker.stopButton",
    "runners.timedUnlocker.subtitle",
    "runners.timedUnlocker.title",
    "sam.actions.commitChanges",
    "sam.actions.commitNow",
    "sam.actions.lockAll",
    "sam.actions.lockSelected",
    "sam.actions.resetPending",
    "sam.actions.unlockAll",
    "sam.actions.unlockSelected",
    "sam.confirm.cancel",
    "sam.confirm.commitBody",
    "sam.confirm.commitTitle",
    "sam.confirm.lockAllBody",
    "sam.confirm.lockAllTitle",
    "sam.confirm.proceed",
    "sam.confirm.unlockAllBody",
    "sam.confirm.unlockAllTitle",
    "sam.filters.all",
    "sam.filters.hidden",
    "sam.filters.locked",
    "sam.filters.unlocked",
    "sam.globalPercent",
    "sam.hiddenBadge",
    "sam.lockedState",
    "sam.pendingSummary",
    "sam.progressSummary",
    "sam.protectedBadge",
    "sam.protectedTooltip",
    "sam.rarity.common",
    "sam.rarity.epic",
    "sam.rarity.label",
    "sam.rarity.legendary",
    "sam.rarity.rare",
    "sam.rarity.uncommon",
    "sam.searchPlaceholder",
    "sam.sortOptions.default",
    "sam.sortOptions.lockedFirst",
    "sam.sortOptions.name",
    "sam.sortOptions.rarityAsc",
    "sam.sortOptions.rarityDesc",
    "sam.sortOptions.unlockedFirst",
    "sam.source.local_schema",
    "sam.source.steamkit_cm",
    "sam.source.web_api",
    "sam.stats.empty",
    "sam.stats.idColumn",
    "sam.stats.incrementOnly",
    "sam.stats.nameColumn",
    "sam.stats.protected",
    "sam.stats.saveStats",
    "sam.stats.typeColumn",
    "sam.stats.valueColumn",
    "sam.subtitle",
    "sam.tabs.achievements",
    "sam.tabs.stats",
    "sam.title",
    "sam.toasts.commitError",
    "sam.toasts.committed",
    "sam.toasts.loadError",
    "sam.unlockedAt",
    "settings.about.author",
    "settings.about.description",
    "settings.about.licenseBadge",
    "settings.about.pillars.0",
    "settings.about.pillars.1",
    "settings.about.pillars.2",
    "settings.about.title",
    "settings.appearance.animatedThemesTitle",
    "settings.appearance.clearBgButton",
    "settings.appearance.colorThemesTitle",
    "settings.appearance.customBgDesc",
    "settings.appearance.customBgTitle",
    "settings.appearance.fontDesc",
    "settings.appearance.fontTitle",
    "settings.appearance.fpsBalanced",
    "settings.appearance.fpsEco",
    "settings.appearance.fpsLabel",
    "settings.appearance.fpsUltra",
    "settings.appearance.freeBanner",
    "settings.appearance.intensityLabel",
    "settings.appearance.mouseParallaxLabel",
    "settings.appearance.previewCursorHint",
    "settings.appearance.previewStageBadge",
    "settings.appearance.uploadBgButton",
    "settings.faq.items.0.a",
    "settings.faq.items.0.q",
    "settings.faq.items.1.a",
    "settings.faq.items.1.q",
    "settings.faq.items.2.a",
    "settings.faq.items.2.q",
    "settings.faq.items.3.a",
    "settings.faq.items.3.q",
    "settings.faq.items.4.a",
    "settings.faq.items.4.q",
    "settings.faq.title",
    "settings.general.antiAwayDesc",
    "settings.general.antiAwayLabel",
    "settings.general.cardStyleBanner",
    "settings.general.cardStyleCover",
    "settings.general.cardStyleDesc",
    "settings.general.cardStyleLabel",
    "settings.general.closeToTrayDesc",
    "settings.general.closeToTrayLabel",
    "settings.general.disableTooltipsDesc",
    "settings.general.disableTooltipsLabel",
    "settings.general.languageDesc",
    "settings.general.languageLabel",
    "settings.general.startMinimizedDesc",
    "settings.general.startMinimizedLabel",
    "settings.steamApi.clearButton",
    "settings.steamApi.cookiesDesc",
    "settings.steamApi.cookiesTitle",
    "settings.steamApi.loginSecureLabel",
    "settings.steamApi.loginSecurePlaceholder",
    "settings.steamApi.saveButton",
    "settings.steamApi.sessionIdLabel",
    "settings.steamApi.sessionIdPlaceholder",
    "settings.steamApi.webApiDesc",
    "settings.steamApi.webApiPlaceholder",
    "settings.steamApi.webApiTitle",
    "settings.subtitle",
    "settings.tabs.about",
    "settings.tabs.appearance",
    "settings.tabs.discord",
    "settings.tabs.faq",
    "settings.tabs.general",
    "settings.tabs.steamApi",
    "settings.title",
    "signIn.credentials.passwordLabel",
    "signIn.credentials.passwordPlaceholder",
    "signIn.credentials.rememberLabel",
    "signIn.credentials.submitButton",
    "signIn.credentials.submitting",
    "signIn.credentials.usernameLabel",
    "signIn.credentials.usernamePlaceholder",
    "signIn.guard.cancelButton",
    "signIn.guard.codePlaceholder",
    "signIn.guard.deviceCodeDesc",
    "signIn.guard.deviceConfirmDesc",
    "signIn.guard.emailCodeDesc",
    "signIn.guard.hintLabel",
    "signIn.guard.submitButton",
    "signIn.guard.title",
    "signIn.heroCaption",
    "signIn.heroList.0",
    "signIn.heroList.1",
    "signIn.heroList.2",
    "signIn.heroList.3",
    "signIn.heroWords.cards",
    "signIn.heroWords.idle",
    "signIn.heroWords.manage",
    "signIn.heroWords.unlock",
    "signIn.local.connectButton",
    "signIn.local.emptyAccounts",
    "signIn.local.mostRecent",
    "signIn.local.refreshAccounts",
    "signIn.local.steamNotInstalled",
    "signIn.local.steamNotRunning",
    "signIn.local.steamRunning",
    "signIn.local.subtitle",
    "signIn.local.title",
    "signIn.qr.approved",
    "signIn.qr.expired",
    "signIn.qr.regenerate",
    "signIn.qr.scanned",
    "signIn.qr.subtitle",
    "signIn.qr.title",
    "signIn.qr.waiting",
    "signIn.savedAccounts.remove",
    "signIn.savedAccounts.signOut",
    "signIn.savedAccounts.switch",
    "signIn.savedAccounts.title",
    "signIn.securityNote",
    "signIn.subtitle",
    "signIn.tabs.credentials",
    "signIn.tabs.local",
    "signIn.tabs.qr",
    "signIn.title",
    "toasts.batchRotated",
    "toasts.discordPinned",
    "toasts.discordUnpinned",
    "toasts.engineOfflineDesc",
    "toasts.engineOfflineTitle",
    "toasts.favoriteAdded",
    "toasts.favoriteRemoved",
    "toasts.idleStarted",
    "toasts.idleStartedAll",
    "toasts.idleStopped",
    "toasts.idleStoppedAll",
    "toasts.preferencesSaved",
    "toasts.trayUnavailableDesc",
    "toasts.trayUnavailableTitle",
    "window.close",
    "window.engineOffline",
    "window.engineOnline",
    "window.engineReconnecting",
    "window.maximize",
    "window.minimize",
];

static FAQ_VI: &[FaqItem] = &[
    FaqItem { q: "Treo game và mở khóa thành tựu (SAM) bằng Ultra Steam Manager có an toàn cho VAC không?", a: "Ứng dụng không can thiệp bộ nhớ trò chơi, không nạp DLL vào tiến trình game chống gian lận. Tuy nhiên, để an toàn tuyệt đối, bạn không nên treo hoặc chỉnh thống kê của các game bảo vệ VAC (như CS2, Dota 2, TF2, Rust) trong lúc đang mở một trận đấu trực tuyến có VAC." },
    FaqItem { q: "Ultra Steam Manager có giới hạn chỉ treo được 32 game không?", a: "Không giới hạn! Bạn có thể bấm \"Treo tất cả\" cho hàng trăm hay hàng nghìn game. Khi vượt quá ngưỡng 32 slot đồng thời của máy chủ Valve, Ultra Steam Manager tự động kích hoạt chế độ Luân phiên lô thông minh (32 game / lô) để mọi trò chơi đều được cộng giờ chơi." },
    FaqItem { q: "Sự khác biệt giữa đăng nhập \"Steam trên máy\" và \"Quét mã QR / Tài khoản\"?", a: "\"Steam trên máy\" giúp đọc nhanh thư viện cục bộ. Để treo game 24/7, mở khóa thành tựu (SAM) trực tiếp lên máy chủ Valve và nhận game Free 1 chạm ngay cả khi tắt Steam Client, hãy đăng nhập qua Quét mã QR hoặc Tài khoản & Mật khẩu." },
    FaqItem { q: "Tại sao một số thành tựu có nhãn \"Máy chủ bảo vệ\" không thể mở khóa?", a: "Một số nhà phát triển đặt quyền cấp phát thành tựu ở phía máy chủ riêng của họ (`ONLY_TRUSTED` / Server-Validated). Theo thiết kế bảo mật của Steam, không công cụ phía máy khách nào có thể ghi đè các thành tựu này." },
    FaqItem { q: "Ultra Steam Manager có thu phí hay khóa giao diện VIP nào không?", a: "Hoàn toàn KHÔNG! Dự án (Open Beta Version) được phát triển bởi @uziii2208 (github.com/uziii2208) theo giấy phép mã nguồn mở MIT - 100% tính năng, 18 giao diện và toàn bộ phông chữ đều mở sẵn miễn phí trọn đời." },
];

static FAQ_EN: &[FaqItem] = &[
    FaqItem { q: "Is Ultra Steam Manager safe regarding VAC (Valve Anti-Cheat)?", a: "Yes - Ultra Steam Manager never injects DLLs into game binaries or modifies game memory. As standard best practice, avoid idling or editing stats of VAC-secured multiplayer games while actively connected to a VAC-secured server." },
    FaqItem { q: "Is Ultra Steam Manager capped at 32 games?", a: "Unlimited! Click \"Idle All\" on hundreds or thousands of titles. Above Valve’s 32 concurrent slot ceiling, Ultra Steam Manager automatically enables Smart 32-Slot Batch Rotation so every game accumulates hours." },
    FaqItem { q: "What is the difference between \"Local Steam Client\" and \"QR / Credentials\" mode?", a: "\"Local Steam Client\" attaches to your already-running desktop Steam process with zero login friction, whereas QR / Credentials connects directly via SteamKit2 so you can idle 24/7 even without Steam installed." },
    FaqItem { q: "Why are some achievements marked \"Server-Protected\"?", a: "Certain games mark achievements as server-trusted (`ONLY_TRUSTED`). By Steam platform design, only the game developer’s dedicated backend server can grant them." },
    FaqItem { q: "Are there any paid tiers, subscriptions, or locked themes?", a: "Zero! Built by @uziii2208 (github.com/uziii2208) as an Open Beta Version under the MIT License - every feature, WebGL shader theme, and font is 100% free forever." },
];

static HERO_WORDS_VI: &[&str] = &["TREO GAME", "CÀY THẺ", "MỞ KHÓA", "QUẢN LÝ"];

static HERO_WORDS_EN: &[&str] = &["IDLE GAMES", "FARM CARDS", "UNLOCK SAM", "MANAGE"];

static PILLARS_VI: &[&str] = &[
    "Miễn phí 100% trọn đời - Không gói trả phí, không quảng cáo, không giới hạn.",
    "Việt hóa bản địa tự nhiên, tìm kiếm thông minh không dấu & chịu lỗi chính tả.",
    "Hiệu năng tối ưu: WebGL1 30fps tự động nghỉ khi ẩn cửa sổ, tiêu thụ cực ít RAM & CPU.",
];

static PILLARS_EN: &[&str] = &[
    "100% Free Forever - Zero paywalls, zero license checks, zero locked themes.",
    "Native Vietnamese-first UX with diacritic-insensitive & typo-tolerant search.",
    "Featherweight resource footprint: auto-pausing 30fps WebGL1 ambient canvas.",
];

static LANGUAGE_OPTIONS: &[LanguageOption] = &[
    LanguageOption {
        id: "vi-VN",
        label: "Vietnamese",
        native_label: "Tiếng Việt",
    },
    LanguageOption {
        id: "en-US",
        label: "English",
        native_label: "English",
    },
];

/// Resolve a stored/requested language tag: `en*` -> English, anything else -> Vietnamese.
pub fn resolve_language(lang: &str) -> Language {
    if lang
        .get(..2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("en"))
    {
        Language::En
    } else {
        Language::Vi
    }
}

pub fn lang_code(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "vi-VN",
        Language::En => "en-US",
    }
}

fn lookup(lang: Language, key: &str) -> Option<&'static str> {
    let index = ENTRIES.binary_search_by(|entry| entry.key.cmp(key)).ok()?;
    let entry = &ENTRIES[index];
    Some(match lang {
        Language::Vi => entry.vi,
        Language::En => entry.en,
    })
}

/// Translate a dotted key. Missing keys fall back to English, then to the key itself.
pub fn t(lang: Language, key: &str) -> String {
    if let Some(value) = lookup(lang, key) {
        return value.to_owned();
    }
    if let Some(value) = lookup(Language::En, key) {
        return value.to_owned();
    }
    key.to_owned()
}

/// Translate a dotted key and substitute every `{{name}}` placeholder from `args`.
///
/// Unknown placeholders are left verbatim and values are inserted without HTML
/// escaping (matching i18next `escapeValue: false`).
pub fn tf(lang: Language, key: &str, args: &[(&str, &str)]) -> String {
    let template = t(lang, key);
    let mut output = String::with_capacity(template.len());
    let mut rest = template.as_str();
    while let Some(start) = rest.find("{{") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let name = &after[..end];
            if let Some((_, value)) = args.iter().find(|(candidate, _)| *candidate == name) {
                output.push_str(value);
            } else {
                output.push_str("{{");
                output.push_str(name);
                output.push_str("}}");
            }
            rest = &after[end + 2..];
        } else {
            output.push_str(&rest[start..]);
            rest = "";
        }
    }
    output.push_str(rest);
    output
}

pub fn faq_items(lang: Language) -> &'static [FaqItem] {
    match lang {
        Language::Vi => FAQ_VI,
        Language::En => FAQ_EN,
    }
}

pub fn hero_words(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Vi => HERO_WORDS_VI,
        Language::En => HERO_WORDS_EN,
    }
}

/// About-page pillar strings (`settings.about.pillars.*`).
pub fn pillars(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Vi => PILLARS_VI,
        Language::En => PILLARS_EN,
    }
}

/// Every flattened dictionary key. Both languages share the exact same set.
pub fn all_keys(_lang: Language) -> &'static [&'static str] {
    KEYS
}

pub fn language_options() -> &'static [LanguageOption] {
    LANGUAGE_OPTIONS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn key_parity_and_count() {
        let vi = all_keys(Language::Vi);
        let en = all_keys(Language::En);
        assert_eq!(vi, en);
        assert!(vi.len() > 200, "expected >200 keys, got {}", vi.len());
        let unique: BTreeSet<&str> = vi.iter().copied().collect();
        assert_eq!(unique.len(), vi.len(), "keys must be unique");
        for key in vi {
            assert!(!key.is_empty());
            assert!(!t(Language::Vi, key).is_empty(), "empty vi value for {key}");
            assert!(!t(Language::En, key).is_empty(), "empty en value for {key}");
        }
    }

    #[test]
    fn includes_faq_hero_pillars_and_tray_keys() {
        let keys: BTreeSet<&str> = all_keys(Language::Vi).iter().copied().collect();
        for key in [
            "settings.faq.items.0.q",
            "settings.faq.items.4.a",
            "signIn.heroWords.idle",
            "signIn.heroList.3",
            "settings.about.pillars.0",
            "settings.about.pillars.2",
            "toasts.trayUnavailableTitle",
            "toasts.trayUnavailableDesc",
        ] {
            assert!(keys.contains(key), "missing key {key}");
        }
        assert_eq!(faq_items(Language::Vi).len(), 5);
        assert_eq!(faq_items(Language::En).len(), 5);
        assert_eq!(hero_words(Language::Vi).len(), 4);
        assert_eq!(hero_words(Language::En).len(), 4);
        assert_eq!(pillars(Language::Vi).len(), 3);
        assert_eq!(pillars(Language::En).len(), 3);
        assert_eq!(
            faq_items(Language::Vi)[0].q,
            t(Language::Vi, "settings.faq.items.0.q")
        );
        assert_eq!(
            faq_items(Language::En)[4].a,
            t(Language::En, "settings.faq.items.4.a")
        );
        assert_eq!(hero_words(Language::Vi)[0], "TREO GAME");
        assert_eq!(hero_words(Language::En)[0], "IDLE GAMES");
        assert_eq!(
            pillars(Language::Vi)[0],
            t(Language::Vi, "settings.about.pillars.0")
        );
        assert_eq!(
            pillars(Language::En)[2],
            t(Language::En, "settings.about.pillars.2")
        );
    }

    #[test]
    fn resolve_language_and_codes() {
        assert_eq!(resolve_language("en"), Language::En);
        assert_eq!(resolve_language("en-US"), Language::En);
        assert_eq!(resolve_language("EN-us"), Language::En);
        assert_eq!(resolve_language("english"), Language::En);
        assert_eq!(resolve_language("vi-VN"), Language::Vi);
        assert_eq!(resolve_language("vi"), Language::Vi);
        assert_eq!(resolve_language("rr"), Language::Vi);
        assert_eq!(resolve_language(""), Language::Vi);
        assert_eq!(lang_code(Language::Vi), "vi-VN");
        assert_eq!(lang_code(Language::En), "en-US");
    }

    #[test]
    fn tf_interpolates_all_placeholders_without_escaping() {
        assert_eq!(
            tf(Language::Vi, "common.selected", &[("count", "3")]),
            "Đã chọn 3"
        );
        assert_eq!(
            tf(Language::En, "common.selected", &[("count", "3")]),
            "3 selected"
        );
        assert_eq!(
            tf(
                Language::Vi,
                "sam.progressSummary",
                &[("unlocked", "12"), ("total", "30"), ("percent", "40")]
            ),
            "Đã đạt 12 / 30 thành tựu (40%)"
        );
        assert_eq!(
            tf(
                Language::En,
                "games.batchInfo",
                &[
                    ("index", "1"),
                    ("total", "2"),
                    ("batch", "30"),
                    ("all", "64")
                ]
            ),
            "Batch 1/2 • Broadcasting 30/64 games to Steam CM"
        );
        assert_eq!(
            tf(Language::Vi, "toasts.idleStarted", &[("name", "<b>&\"x\"")]),
            "Đã bắt đầu treo <b>&\"x\"."
        );
        assert_eq!(
            tf(Language::En, "common.selected", &[("other", "x")]),
            "{{count}} selected"
        );
        assert_eq!(tf(Language::Vi, "settings.tabs.about", &[]), "Giới thiệu");
    }

    #[test]
    fn unknown_key_and_anchor_strings() {
        assert_eq!(t(Language::Vi, "does.not.exist"), "does.not.exist");
        assert_eq!(t(Language::En, "does.not.exist"), "does.not.exist");
        assert_eq!(t(Language::Vi, "settings.tabs.about"), "Giới thiệu");
        assert_eq!(t(Language::En, "settings.tabs.about"), "About");
        assert_eq!(t(Language::Vi, "nav.stopAllIdling"), "Dừng treo tất cả");
        assert_eq!(t(Language::En, "nav.stopAllIdling"), "Stop All Idling");
        assert_eq!(
            t(Language::Vi, "signIn.guard.deviceConfirmDesc"),
            "Hãy mở ứng dụng Steam Mobile và bấm Chấp nhận yêu cầu đăng nhập trên điện thoại."
        );
        assert_eq!(
            t(Language::En, "signIn.guard.deviceConfirmDesc"),
            "Open the Steam Mobile app on your phone and approve the sign-in confirmation."
        );
        assert_eq!(
            t(Language::Vi, "toasts.trayUnavailableTitle"),
            "Không khả dụng khay hệ thống"
        );
        assert_eq!(
            t(Language::Vi, "toasts.trayUnavailableDesc"),
            "Không bật được biểu tượng khay trên môi trường này — cửa sổ sẽ thu nhỏ thay vì ẩn hẳn."
        );
        assert_eq!(
            t(Language::En, "toasts.trayUnavailableTitle"),
            "System tray unavailable"
        );
        assert_eq!(
            t(Language::En, "toasts.trayUnavailableDesc"),
            "Could not create the tray icon in this desktop session — the window will minimize instead of hiding."
        );
        assert_eq!(t(Language::Vi, "games.idleAll"), "Treo tất cả ({{count}})");
        assert_eq!(
            t(Language::Vi, "toasts.preferencesSaved"),
            "Đã cập nhật tùy chọn cài đặt."
        );
        assert_eq!(t(Language::Vi, "nav.quickSearch"), "Tìm kiếm nhanh");
    }

    #[test]
    fn language_options_match_supported_languages() {
        let options = language_options();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].id, "vi-VN");
        assert_eq!(options[0].label, "Vietnamese");
        assert_eq!(options[0].native_label, "Tiếng Việt");
        assert_eq!(options[1].id, "en-US");
        assert_eq!(options[1].label, "English");
        assert_eq!(options[1].native_label, "English");
    }
}
