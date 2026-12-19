// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room Timed Achievement Unlocker, Badge Card Farmer & Engine Bootstrap Coordinator

using System.Globalization;
using System.Net;
using System.Net.Http;
using System.Text.RegularExpressions;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class AutomationEngine : IDisposable
{
    private static readonly HttpClient BadgeHttpClient = CreateBadgeHttpClient();

    private static readonly Regex CardDropsRemainingRegex = new(
        @"(\d+)\s+card\s+drops?\s+remaining",
        RegexOptions.IgnoreCase | RegexOptions.Compiled | RegexOptions.CultureInvariant);

    private static readonly Regex GameCardsAppIdRegex = new(
        @"/gamecards/(\d+)",
        RegexOptions.IgnoreCase | RegexOptions.Compiled | RegexOptions.CultureInvariant);

    private static readonly Regex HoursOnRecordRegex = new(
        @"([\d.,]+)\s*hrs\s+on\s+record",
        RegexOptions.IgnoreCase | RegexOptions.Compiled | RegexOptions.CultureInvariant);

    private static readonly Regex BadgeSpanStripRegex = new(
        @"<span[^>]*>.*?</span>",
        RegexOptions.Singleline | RegexOptions.IgnoreCase | RegexOptions.Compiled | RegexOptions.CultureInvariant);

    private static readonly Regex HtmlTagStripRegex = new(
        @"<[^>]+>",
        RegexOptions.Compiled | RegexOptions.CultureInvariant);

    private static HttpClient CreateBadgeHttpClient()
    {
        var handler = new SocketsHttpHandler
        {
            AllowAutoRedirect = true,
            UseCookies = false,
            AutomaticDecompression = DecompressionMethods.All,
            PooledConnectionLifetime = TimeSpan.FromMinutes(10),
            PooledConnectionIdleTimeout = TimeSpan.FromMinutes(2)
        };

        var client = new HttpClient(handler)
        {
            Timeout = TimeSpan.FromSeconds(15)
        };
        client.DefaultRequestHeaders.UserAgent.ParseAdd("Mozilla/5.0 (Windows NT 10.0; Win64; x64) UltraSteamManager/1.1");
        return client;
    }

    private readonly StorageService _storage;
    private readonly LocalSteamService _localSteam;
    private readonly SteamKitEngine _steamEngine;
    private readonly DiscordRpcService _discordRpc;
    private readonly FreeGamesService _freeGames;

    private readonly object _unlockerLock = new();
    private CancellationTokenSource? _unlockerCts;
    private TimedUnlockerState _unlockerState;

    private readonly object _farmerLock = new();
    private CancellationTokenSource? _farmerCts;
    private CardFarmerState _farmerState;
    private Dictionary<int, int> _initialDropsByApp = [];

    public bool IsDesktopWebView { get; set; }

    public AutomationEngine(
        StorageService storage,
        LocalSteamService localSteam,
        SteamKitEngine steamEngine,
        DiscordRpcService discordRpc,
        FreeGamesService freeGames)
    {
        _storage = storage;
        _localSteam = localSteam;
        _steamEngine = steamEngine;
        _discordRpc = discordRpc;
        _freeGames = freeGames;

        var savedUnlocker = _storage.GetTimedUnlockerSettings();
        _unlockerState = new TimedUnlockerState
        {
            IsRunning = false,
            IntervalMinSec = savedUnlocker.IntervalMinSec,
            IntervalMaxSec = savedUnlocker.IntervalMaxSec,
            IdleWhileUnlocking = savedUnlocker.IdleWhileUnlocking,
            SkipHidden = savedUnlocker.SkipHidden,
            Queue = savedUnlocker.Queue
        };

        var prefs = _storage.GetPreferences();
        _farmerState = new CardFarmerState
        {
            IsRunning = false,
            HasCommunityCookies = HasValidCookies(prefs)
        };
    }

    public EngineBootstrapState GetBootstrapState()
    {
        var prefs = _storage.GetPreferences();
        return new EngineBootstrapState
        {
            EngineVersion = "Open Beta Version",
            IsDesktopWebView = IsDesktopWebView,
            IsSteamInstalled = _localSteam.IsSteamInstalled(),
            IsSteamRunning = _localSteam.IsSteamRunning(),
            ActiveAccount = _steamEngine.GetActiveAccount(),
            SavedAccounts = _steamEngine.GetSavedAccounts(),
            Preferences = prefs,
            Idling = _steamEngine.GetIdlingStatus(),
            Favorites = _storage.GetFavorites(),
            TimedUnlocker = GetTimedUnlockerState(),
            CardFarmer = GetCardFarmerState(prefs),
            DiscordRpc = _discordRpc.GetStatus(),
            FreeGiveawayCount = _freeGames.CachedGiveawayCount
        };
    }

    // =========================================================================
    // 1. TIMED ACHIEVEMENT UNLOCKER
    // =========================================================================

    public TimedUnlockerState GetTimedUnlockerState()
    {
        lock (_unlockerLock)
        {
            return CloneUnlockerState(_unlockerState);
        }
    }

    public TimedUnlockerState UpdateUnlockerConfig(TimedUnlockerConfigRequest req)
    {
        var minSec = Math.Clamp(req.IntervalMinSec <= 0 ? 30 : req.IntervalMinSec, 5, 3600);
        var maxSec = Math.Clamp(req.IntervalMaxSec <= 0 ? 90 : req.IntervalMaxSec, minSec, 7200);
        var cleanQueue = (req.Queue ?? [])
            .Where(q => q.AppId > 0)
            .GroupBy(q => q.AppId)
            .Select(g => new QueuedGameRef
            {
                AppId = g.Key,
                Name = string.IsNullOrWhiteSpace(g.First().Name)
                    ? _steamEngine.GetKnownGameName(g.Key)
                    : g.First().Name
            })
            .ToList();

        _storage.SaveTimedUnlockerSettings(new StoredTimedUnlockerSettings
        {
            IntervalMinSec = minSec,
            IntervalMaxSec = maxSec,
            IdleWhileUnlocking = req.IdleWhileUnlocking,
            SkipHidden = req.SkipHidden,
            Queue = cleanQueue
        });

        lock (_unlockerLock)
        {
            _unlockerState.IntervalMinSec = minSec;
            _unlockerState.IntervalMaxSec = maxSec;
            _unlockerState.IdleWhileUnlocking = req.IdleWhileUnlocking;
            _unlockerState.SkipHidden = req.SkipHidden;
            _unlockerState.Queue = cleanQueue;

            if (!_unlockerState.IsRunning)
            {
                _unlockerState.CurrentAppId = null;
                _unlockerState.CurrentAppName = null;
                _unlockerState.NextAchievementName = null;
                _unlockerState.NextUnlockAtMs = null;
            }

            return CloneUnlockerState(_unlockerState);
        }
    }

    public TimedUnlockerState StartTimedUnlocker()
    {
        if (_steamEngine.GetActiveAccount() is null)
            throw new InvalidOperationException("Vui lòng đăng nhập tài khoản Steam trước khi chạy Mở khóa hẹn giờ.");

        CancellationTokenSource cts;
        lock (_unlockerLock)
        {
            if (_unlockerState.IsRunning)
                return CloneUnlockerState(_unlockerState);

            if (_unlockerState.Queue.Count == 0)
                throw new InvalidOperationException("Hàng đợi trò chơi đang trống. Vui lòng thêm ít nhất 1 trò chơi.");

            _unlockerCts?.Cancel();
            _unlockerCts?.Dispose();
            cts = new CancellationTokenSource();
            _unlockerCts = cts;

            _unlockerState.IsRunning = true;
            _unlockerState.StartedAtMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            _unlockerState.UnlockedThisSession = 0;
        }

        _ = Task.Run(() => RunTimedUnlockerLoopAsync(cts.Token));
        return GetTimedUnlockerState();
    }

    public TimedUnlockerState StopTimedUnlocker()
    {
        CancellationTokenSource? cts;
        lock (_unlockerLock)
        {
            cts = _unlockerCts;
            _unlockerCts = null;
            _unlockerState.IsRunning = false;
            _unlockerState.NextUnlockAtMs = null;
            _unlockerState.NextAchievementName = null;
            _unlockerState.CurrentAppId = null;
            _unlockerState.CurrentAppName = null;
        }

        try { cts?.Cancel(); } catch { }
        cts?.Dispose();
        _steamEngine.SetOverlayIdlingApps("unlocker", []);

        return GetTimedUnlockerState();
    }

    private async Task RunTimedUnlockerLoopAsync(CancellationToken ct)
    {
        try
        {
            while (!ct.IsCancellationRequested)
            {
                QueuedGameRef? headGame;
                bool skipHidden;
                bool idleWhile;
                int minSec;
                int maxSec;

                lock (_unlockerLock)
                {
                    headGame = _unlockerState.Queue.FirstOrDefault();
                    skipHidden = _unlockerState.SkipHidden;
                    idleWhile = _unlockerState.IdleWhileUnlocking;
                    minSec = _unlockerState.IntervalMinSec;
                    maxSec = _unlockerState.IntervalMaxSec;
                }

                if (headGame is null)
                    break;

                var sam = await _steamEngine.GetSamDataAsync(headGame.AppId);
                var candidates = sam.Achievements
                    .Where(a => !a.Achieved && !a.ProtectedByServer && (!skipHidden || !a.Hidden))
                    .OrderByDescending(a => a.GlobalPercent ?? 50.0)
                    .ToList();

                if (candidates.Count == 0)
                {
                    // Remove finished game from queue and advance
                    lock (_unlockerLock)
                    {
                        _unlockerState.Queue.RemoveAll(q => q.AppId == headGame.AppId);
                        PersistQueueLocked();
                    }
                    continue;
                }

                var nextAch = candidates[0];
                var delaySec = Random.Shared.Next(minSec, Math.Max(minSec, maxSec) + 1);
                var targetMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() + (delaySec * 1000L);

                if (idleWhile)
                    _steamEngine.SetOverlayIdlingApps("unlocker", [headGame.AppId]);
                else
                    _steamEngine.SetOverlayIdlingApps("unlocker", []);

                lock (_unlockerLock)
                {
                    _unlockerState.CurrentAppId = headGame.AppId;
                    _unlockerState.CurrentAppName = string.IsNullOrWhiteSpace(sam.GameName) ? headGame.Name : sam.GameName;
                    _unlockerState.NextAchievementName = nextAch.Name;
                    _unlockerState.NextUnlockAtMs = targetMs;
                    _unlockerState.RemainingCount = candidates.Count;
                }

                await Task.Delay(TimeSpan.FromSeconds(delaySec), ct);

                await _steamEngine.UpdateSamAchievementsAsync(headGame.AppId, [nextAch.Id], []);
                var unlockedAt = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

                lock (_unlockerLock)
                {
                    _unlockerState.UnlockedThisSession++;
                    _unlockerState.RemainingCount = Math.Max(0, candidates.Count - 1);
                    _unlockerState.RecentUnlocks.Insert(0, new RecentUnlockItem
                    {
                        AppId = headGame.AppId,
                        GameName = string.IsNullOrWhiteSpace(sam.GameName) ? headGame.Name : sam.GameName,
                        AchievementId = nextAch.Id,
                        AchievementName = nextAch.Name,
                        IconUrl = nextAch.IconUnlocked,
                        UnlockedAtMs = unlockedAt
                    });

                    if (_unlockerState.RecentUnlocks.Count > 40)
                        _unlockerState.RecentUnlocks.RemoveRange(40, _unlockerState.RecentUnlocks.Count - 40);
                }
            }
        }
        catch (OperationCanceledException)
        {
            // Expected on stop
        }
        catch
        {
            // Halt cleanly on session loss
        }
        finally
        {
            _steamEngine.SetOverlayIdlingApps("unlocker", []);
            lock (_unlockerLock)
            {
                if (!ct.IsCancellationRequested)
                {
                    _unlockerState.IsRunning = false;
                    _unlockerState.CurrentAppId = null;
                    _unlockerState.CurrentAppName = null;
                    _unlockerState.NextAchievementName = null;
                    _unlockerState.NextUnlockAtMs = null;
                }
            }
        }
    }

    private void PersistQueueLocked()
    {
        _storage.SaveTimedUnlockerSettings(new StoredTimedUnlockerSettings
        {
            IntervalMinSec = _unlockerState.IntervalMinSec,
            IntervalMaxSec = _unlockerState.IntervalMaxSec,
            IdleWhileUnlocking = _unlockerState.IdleWhileUnlocking,
            SkipHidden = _unlockerState.SkipHidden,
            Queue = _unlockerState.Queue
        });
    }

    // =========================================================================
    // 2. TRADING CARD FARMER (STEAM COMMUNITY BADGE SCRAPER)
    // =========================================================================

    public CardFarmerState GetCardFarmerState(AppPreferences? prefs = null)
    {
        prefs ??= _storage.GetPreferences();
        lock (_farmerLock)
        {
            _farmerState.HasCommunityCookies = HasValidCookies(prefs);
            return CloneFarmerState(_farmerState);
        }
    }

    public async Task<CardFarmerState> ScanBadgeDropsAsync()
    {
        var prefs = _storage.GetPreferences();
        var hasCookies = HasValidCookies(prefs);

        if (!hasCookies)
        {
            lock (_farmerLock)
            {
                _farmerState.HasCommunityCookies = false;
                return CloneFarmerState(_farmerState);
            }
        }

        var discovered = await ScrapeBadgesWithDropsAsync(
            prefs.SteamSessionIdCookie!,
            prefs.SteamLoginSecureCookie!);

        lock (_farmerLock)
        {
            _farmerState.HasCommunityCookies = true;
            foreach (var g in discovered)
            {
                _initialDropsByApp.TryAdd(g.AppId, g.DropsRemaining);
            }

            if (_farmerState.IsRunning)
            {
                ReconcileRunningFarmerLocked(discovered);
            }
            else
            {
                _farmerState.ActiveGames = [];
                _farmerState.QueuedGames = discovered;
            }

            return CloneFarmerState(_farmerState);
        }
    }

    public async Task<CardFarmerState> StartCardFarmerAsync()
    {
        var prefs = _storage.GetPreferences();
        if (!HasValidCookies(prefs))
        {
            throw new InvalidOperationException(
                "Vui lòng cấu hình cookie sessionid và steamLoginSecure trong Cài đặt để quét huy hiệu Steam Community.");
        }

        if (_steamEngine.GetActiveAccount() is null)
        {
            throw new InvalidOperationException("Vui lòng đăng nhập tài khoản Steam trước khi chạy Farm thẻ bài.");
        }

        var discovered = await ScrapeBadgesWithDropsAsync(
            prefs.SteamSessionIdCookie!,
            prefs.SteamLoginSecureCookie!);

        CancellationTokenSource cts;
        List<int> appsToIdle;

        lock (_farmerLock)
        {
            _farmerCts?.Cancel();
            _farmerCts?.Dispose();
            cts = new CancellationTokenSource();
            _farmerCts = cts;

            _initialDropsByApp = discovered.ToDictionary(g => g.AppId, g => g.DropsRemaining);
            _farmerState.HasCommunityCookies = true;
            _farmerState.CompletedGames = [];
            _farmerState.CardsDroppedThisSession = 0;

            if (discovered.Count == 0)
            {
                _farmerState.IsRunning = false;
                _farmerState.ActiveGames = [];
                _farmerState.QueuedGames = [];
                _farmerState.NextCheckAtMs = null;
                appsToIdle = [];
            }
            else
            {
                _farmerState.IsRunning = true;
                _farmerState.StartedAtMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                _farmerState.NextCheckAtMs = _farmerState.StartedAtMs + (5 * 60 * 1000L);
                PartitionActiveAndQueuedLocked(discovered);
                appsToIdle = _farmerState.ActiveGames.Select(a => a.AppId).ToList();
            }
        }

        _steamEngine.SetOverlayIdlingApps("farmer", appsToIdle);

        if (appsToIdle.Count > 0)
        {
            _ = Task.Run(() => RunCardFarmerLoopAsync(cts.Token));
        }

        return GetCardFarmerState(prefs);
    }

    public CardFarmerState StopCardFarmer()
    {
        CancellationTokenSource? cts;
        lock (_farmerLock)
        {
            cts = _farmerCts;
            _farmerCts = null;

            if (_farmerState.ActiveGames.Count > 0)
            {
                var mergedBack = _farmerState.ActiveGames
                    .Select(a => new FarmerQueuedGame
                    {
                        AppId = a.AppId,
                        Name = a.Name,
                        DropsRemaining = a.DropsRemaining,
                        PlaytimeHours = a.PlaytimeHours
                    })
                    .Concat(_farmerState.QueuedGames)
                    .GroupBy(g => g.AppId)
                    .Select(g => g.First())
                    .ToList();

                _farmerState.QueuedGames = mergedBack;
                _farmerState.ActiveGames = [];
            }

            _farmerState.IsRunning = false;
            _farmerState.NextCheckAtMs = null;
        }

        try { cts?.Cancel(); } catch { }
        cts?.Dispose();
        _steamEngine.SetOverlayIdlingApps("farmer", []);

        return GetCardFarmerState();
    }

    private async Task RunCardFarmerLoopAsync(CancellationToken ct)
    {
        try
        {
            while (!ct.IsCancellationRequested)
            {
                lock (_farmerLock)
                {
                    _farmerState.NextCheckAtMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() + (5 * 60 * 1000L);
                }

                await Task.Delay(TimeSpan.FromMinutes(5), ct);

                var prefs = _storage.GetPreferences();
                if (!HasValidCookies(prefs))
                    break;

                var discovered = await ScrapeBadgesWithDropsAsync(
                    prefs.SteamSessionIdCookie!,
                    prefs.SteamLoginSecureCookie!);

                List<int> appsToIdle;
                bool keepRunning;

                lock (_farmerLock)
                {
                    ReconcileRunningFarmerLocked(discovered);
                    keepRunning = _farmerState.IsRunning;
                    appsToIdle = _farmerState.ActiveGames.Select(a => a.AppId).ToList();
                }

                _steamEngine.SetOverlayIdlingApps("farmer", appsToIdle);
                if (!keepRunning)
                    break;
            }
        }
        catch (OperationCanceledException)
        {
            // Normal stop
        }
        finally
        {
            if (!ct.IsCancellationRequested)
            {
                _steamEngine.SetOverlayIdlingApps("farmer", []);
                lock (_farmerLock)
                {
                    _farmerState.IsRunning = false;
                    _farmerState.NextCheckAtMs = null;
                }
            }
        }
    }

    private void ReconcileRunningFarmerLocked(List<FarmerQueuedGame> freshList)
    {
        var previousDrops = _farmerState.ActiveGames
            .ToDictionary(a => a.AppId, a => (a.Name, a.DropsRemaining));
        foreach (var q in _farmerState.QueuedGames)
            previousDrops.TryAdd(q.AppId, (q.Name, q.DropsRemaining));

        var freshById = freshList.ToDictionary(g => g.AppId);

        foreach (var (oldAppId, (oldName, oldRemaining)) in previousDrops)
        {
            if (freshById.TryGetValue(oldAppId, out var current))
            {
                if (current.DropsRemaining < oldRemaining)
                {
                    _farmerState.CardsDroppedThisSession += (oldRemaining - current.DropsRemaining);
                }
            }
            else
            {
                // All remaining drops finished!
                _farmerState.CardsDroppedThisSession += oldRemaining;
                if (_farmerState.CompletedGames.All(c => c.AppId != oldAppId))
                {
                    _farmerState.CompletedGames.Add(new QueuedGameRef
                    {
                        AppId = oldAppId,
                        Name = oldName
                    });
                }
            }
        }

        foreach (var g in freshList)
            _initialDropsByApp.TryAdd(g.AppId, g.DropsRemaining);

        if (freshList.Count == 0)
        {
            _farmerState.ActiveGames = [];
            _farmerState.QueuedGames = [];
            _farmerState.IsRunning = false;
            _farmerState.NextCheckAtMs = null;
            return;
        }

        PartitionActiveAndQueuedLocked(freshList);
    }

    private void PartitionActiveAndQueuedLocked(List<FarmerQueuedGame> allRemaining)
    {
        // Prefer solo-idling games with >= 2.0h playtime for fastest drops; otherwise batch up to 24 < 2.0h games
        var readyForFastDrops = allRemaining
            .Where(g => g.PlaytimeHours >= 2.0)
            .OrderBy(g => g.DropsRemaining)
            .ThenByDescending(g => g.PlaytimeHours)
            .ToList();

        List<FarmerQueuedGame> activePick;
        if (readyForFastDrops.Count > 0)
        {
            activePick = readyForFastDrops.Take(1).ToList();
        }
        else
        {
            activePick = allRemaining
                .OrderByDescending(g => g.PlaytimeHours)
                .Take(24)
                .ToList();
        }

        var activeIds = activePick.Select(a => a.AppId).ToHashSet();

        _farmerState.ActiveGames = activePick.Select(a => new FarmerActiveGame
        {
            AppId = a.AppId,
            Name = a.Name,
            DropsRemaining = a.DropsRemaining,
            InitialDrops = _initialDropsByApp.GetValueOrDefault(a.AppId, a.DropsRemaining),
            PlaytimeHours = a.PlaytimeHours
        }).ToList();

        _farmerState.QueuedGames = allRemaining
            .Where(g => !activeIds.Contains(g.AppId))
            .ToList();
    }

    private async Task<List<FarmerQueuedGame>> ScrapeBadgesWithDropsAsync(
        string sessionIdCookie,
        string loginSecureCookie)
    {
        var resultsByApp = new Dictionary<int, FarmerQueuedGame>();

        var cookieHeader =
            $"sessionid={sessionIdCookie.Trim()}; steamLoginSecure={loginSecureCookie.Trim()}; Steam_Language=english";

        for (var page = 1; page <= 5; page++)
        {
            var url = page == 1
                ? "https://steamcommunity.com/my/badges/?l=english"
                : $"https://steamcommunity.com/my/badges/?l=english&p={page}";

            using var req = new HttpRequestMessage(HttpMethod.Get, url);
            req.Headers.TryAddWithoutValidation("Cookie", cookieHeader);

            string html;
            try
            {
                using var resp = await BadgeHttpClient.SendAsync(req);
                if (!resp.IsSuccessStatusCode)
                    break;
                html = await resp.Content.ReadAsStringAsync();
            }
            catch
            {
                break;
            }

            if (string.IsNullOrWhiteSpace(html) ||
                html.Contains("loginForm", StringComparison.OrdinalIgnoreCase))
            {
                break;
            }

            var rows = html.Split("badge_row ", StringSplitOptions.RemoveEmptyEntries);
            for (var i = 1; i < rows.Length; i++)
            {
                var block = rows[i];

                var dropsMatch = CardDropsRemainingRegex.Match(block);
                if (!dropsMatch.Success || !int.TryParse(dropsMatch.Groups[1].Value, out var drops) || drops <= 0)
                    continue;

                var appMatch = GameCardsAppIdRegex.Match(block);
                if (!appMatch.Success || !int.TryParse(appMatch.Groups[1].Value, out var appId) || appId <= 0)
                    continue;

                double playtimeHours = 0;
                var hoursMatch = HoursOnRecordRegex.Match(block);
                if (hoursMatch.Success)
                {
                    var cleanHours = hoursMatch.Groups[1].Value.Replace(",", "");
                    _ = double.TryParse(cleanHours, NumberStyles.Float, CultureInfo.InvariantCulture, out playtimeHours);
                }

                var gameName = ExtractBadgeTitle(block);
                if (string.IsNullOrWhiteSpace(gameName))
                    gameName = _steamEngine.GetKnownGameName(appId);

                resultsByApp[appId] = new FarmerQueuedGame
                {
                    AppId = appId,
                    Name = gameName,
                    DropsRemaining = drops,
                    PlaytimeHours = Math.Round(playtimeHours, 1)
                };
            }

            if (!html.Contains($"p={page + 1}", StringComparison.OrdinalIgnoreCase))
                break;
        }

        return resultsByApp.Values
            .OrderByDescending(g => g.PlaytimeHours >= 2.0)
            .ThenBy(g => g.DropsRemaining)
            .ThenBy(g => g.Name, StringComparer.OrdinalIgnoreCase)
            .ToList();
    }

    private static string ExtractBadgeTitle(string badgeHtmlBlock)
    {
        var titleIdx = badgeHtmlBlock.IndexOf("badge_title\"", StringComparison.OrdinalIgnoreCase);
        if (titleIdx < 0)
            return string.Empty;

        var gtIdx = badgeHtmlBlock.IndexOf('>', titleIdx);
        if (gtIdx < 0)
            return string.Empty;

        var endDivIdx = badgeHtmlBlock.IndexOf("</div>", gtIdx, StringComparison.OrdinalIgnoreCase);
        if (endDivIdx < 0)
            return string.Empty;

        var inner = badgeHtmlBlock[(gtIdx + 1)..endDivIdx];
        // Remove <span class="badge_view_details">...</span>
        inner = BadgeSpanStripRegex.Replace(inner, string.Empty);
        inner = HtmlTagStripRegex.Replace(inner, string.Empty);
        inner = WebUtility.HtmlDecode(inner).Replace('\u00A0', ' ').Trim();
        return inner;
    }

    private static bool HasValidCookies(AppPreferences prefs) =>
        !string.IsNullOrWhiteSpace(prefs.SteamSessionIdCookie) &&
        !string.IsNullOrWhiteSpace(prefs.SteamLoginSecureCookie);

    private static TimedUnlockerState CloneUnlockerState(TimedUnlockerState src) => new()
    {
        IsRunning = src.IsRunning,
        StartedAtMs = src.StartedAtMs,
        IntervalMinSec = src.IntervalMinSec,
        IntervalMaxSec = src.IntervalMaxSec,
        IdleWhileUnlocking = src.IdleWhileUnlocking,
        SkipHidden = src.SkipHidden,
        Queue = src.Queue.Select(q => new QueuedGameRef { AppId = q.AppId, Name = q.Name }).ToList(),
        CurrentAppId = src.CurrentAppId,
        CurrentAppName = src.CurrentAppName,
        NextAchievementName = src.NextAchievementName,
        NextUnlockAtMs = src.NextUnlockAtMs,
        UnlockedThisSession = src.UnlockedThisSession,
        RemainingCount = src.RemainingCount,
        RecentUnlocks = src.RecentUnlocks.Select(r => new RecentUnlockItem
        {
            AppId = r.AppId,
            GameName = r.GameName,
            AchievementId = r.AchievementId,
            AchievementName = r.AchievementName,
            IconUrl = r.IconUrl,
            UnlockedAtMs = r.UnlockedAtMs
        }).ToList()
    };

    private static CardFarmerState CloneFarmerState(CardFarmerState src) => new()
    {
        IsRunning = src.IsRunning,
        StartedAtMs = src.StartedAtMs,
        HasCommunityCookies = src.HasCommunityCookies,
        ActiveGames = src.ActiveGames.Select(a => new FarmerActiveGame
        {
            AppId = a.AppId,
            Name = a.Name,
            DropsRemaining = a.DropsRemaining,
            InitialDrops = a.InitialDrops,
            PlaytimeHours = a.PlaytimeHours
        }).ToList(),
        QueuedGames = src.QueuedGames.Select(q => new FarmerQueuedGame
        {
            AppId = q.AppId,
            Name = q.Name,
            DropsRemaining = q.DropsRemaining,
            PlaytimeHours = q.PlaytimeHours
        }).ToList(),
        CompletedGames = src.CompletedGames.Select(c => new QueuedGameRef
        {
            AppId = c.AppId,
            Name = c.Name
        }).ToList(),
        CardsDroppedThisSession = src.CardsDroppedThisSession,
        NextCheckAtMs = src.NextCheckAtMs
    };

    public void Dispose()
    {
        try { _unlockerCts?.Cancel(); } catch { }
        try { _farmerCts?.Cancel(); } catch { }
        _unlockerCts?.Dispose();
        _farmerCts?.Dispose();
    }
}
