// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room Local Steam Registry, VDF/ACF Library, Community XML & Local Stats Reader

using System.Collections.Concurrent;
using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Xml.Linq;
using Microsoft.Win32;
using SteamKit2;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class LocalSteamService
{
    private static readonly HashSet<int> ExcludedToolAppIds =
    [
        228980, // Steamworks Common Redistributables
        250820  // SteamVR
    ];

    private readonly HttpClient _httpClient;
    private readonly SamSchemaParser _samParser;
    private readonly ConcurrentDictionary<string, (string? PersonaName, string? AvatarUrl)> _profileXmlCache = new();
    private readonly ConcurrentDictionary<(string SteamId, int AppId), Dictionary<uint, uint>> _localStatOverrides = new();
    private readonly ConcurrentDictionary<(string SteamId, int AppId), Dictionary<(uint StatId, int BitIndex), long>> _localUnlockOverrides = new();

    private readonly object _probeCacheLock = new();
    private string? _cachedSteamInstallPath;
    private long _steamInstallCheckedAtTickMs;
    private bool _hasSteamInstallCache;

    private bool _cachedIsSteamRunning;
    private long _steamRunningCheckedAtTickMs;
    private bool _hasSteamRunningCache;

    public LocalSteamService(HttpClient httpClient, SamSchemaParser samParser)
    {
        _httpClient = httpClient;
        _samParser = samParser;
    }

    public string? GetSteamInstallPath()
    {
        var now = Environment.TickCount64;
        lock (_probeCacheLock)
        {
            if (_hasSteamInstallCache && now - _steamInstallCheckedAtTickMs < 30_000L)
            {
                return _cachedSteamInstallPath;
            }
        }

        var resolved = ResolveSteamInstallPathUncached();
        lock (_probeCacheLock)
        {
            _cachedSteamInstallPath = resolved;
            _steamInstallCheckedAtTickMs = Environment.TickCount64;
            _hasSteamInstallCache = true;
        }

        return resolved;
    }

    private static string? ResolveSteamInstallPathUncached()
    {
        try
        {
            using var hkcu = Registry.CurrentUser.OpenSubKey(@"Software\Valve\Steam");
            var path = hkcu?.GetValue("SteamPath") as string
                       ?? hkcu?.GetValue("SteamExe") as string;

            if (!string.IsNullOrWhiteSpace(path))
            {
                var normalized = path.Replace('/', Path.DirectorySeparatorChar);
                if (normalized.EndsWith("steam.exe", StringComparison.OrdinalIgnoreCase))
                    normalized = Path.GetDirectoryName(normalized) ?? normalized;

                if (Directory.Exists(normalized))
                    return normalized;
            }

            using var hklm = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\WOW6432Node\Valve\Steam");
            var installPath = hklm?.GetValue("InstallPath") as string;
            if (!string.IsNullOrWhiteSpace(installPath) && Directory.Exists(installPath))
                return installPath;
        }
        catch
        {
            // Ignore registry errors
        }

        var defaultPath = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86),
            "Steam");
        return Directory.Exists(defaultPath) ? defaultPath : null;
    }

    public bool IsSteamInstalled() => GetSteamInstallPath() is not null;

    public bool IsSteamRunning()
    {
        var now = Environment.TickCount64;
        lock (_probeCacheLock)
        {
            if (_hasSteamRunningCache && now - _steamRunningCheckedAtTickMs < 6_000L)
            {
                return _cachedIsSteamRunning;
            }
        }

        var running = false;
        Process[]? procs = null;
        try
        {
            procs = Process.GetProcessesByName("steam");
            running = procs.Length > 0;
        }
        catch
        {
            running = false;
        }
        finally
        {
            if (procs is not null)
            {
                foreach (var p in procs)
                {
                    try { p.Dispose(); } catch { }
                }
            }
        }

        lock (_probeCacheLock)
        {
            _cachedIsSteamRunning = running;
            _steamRunningCheckedAtTickMs = Environment.TickCount64;
            _hasSteamRunningCache = true;
        }

        return running;
    }

    public uint GetActiveSteamAccountId32()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(@"Software\Valve\Steam\ActiveProcess");
            var raw = key?.GetValue("ActiveUser");
            if (raw is int i && i > 0)
                return unchecked((uint)i);
        }
        catch
        {
            // Ignore
        }
        return 0;
    }

    public async Task<List<LocalSteamAccountCandidate>> GetLocalAccountCandidatesAsync()
    {
        var steamPath = GetSteamInstallPath();
        if (steamPath is null)
            return [];

        var loginUsersPath = Path.Combine(steamPath, "config", "loginusers.vdf");
        if (!File.Exists(loginUsersPath))
            return [];

        var root = VdfTextParser.ParseFile(loginUsersPath);
        var usersNode = root["users"] ?? root;
        var activeAccount32 = GetActiveSteamAccountId32();

        var candidates = new List<LocalSteamAccountCandidate>();
        foreach (var (steamIdStr, userNode) in usersNode.Children)
        {
            if (!ulong.TryParse(steamIdStr, out var steamId64) || steamId64 < 76561197960265728UL)
                continue;

            var accountName = userNode.GetString("AccountName", string.Empty) ?? string.Empty;
            var personaName = userNode.GetString("PersonaName", accountName) ?? accountName;
            var mostRecent = userNode.GetBool("MostRecent", false);
            var timestamp = userNode.GetLong("Timestamp", 0);

            var sid = new SteamID(steamId64);
            if (activeAccount32 != 0 && sid.AccountID == activeAccount32)
                mostRecent = true;

            candidates.Add(new LocalSteamAccountCandidate
            {
                SteamId = steamIdStr,
                AccountName = accountName,
                PersonaName = string.IsNullOrWhiteSpace(personaName) ? accountName : personaName,
                AvatarUrl = null,
                MostRecent = mostRecent,
                Timestamp = timestamp
            });
        }

        // Enrich avatars & latest persona names concurrently via public Steam Community XML
        var enrichTasks = candidates.Select(async candidate =>
        {
            var (xmlPersona, xmlAvatar) = await FetchCommunityProfileXmlAsync(candidate.SteamId);
            if (!string.IsNullOrWhiteSpace(xmlAvatar))
                candidate.AvatarUrl = xmlAvatar;
            if (!string.IsNullOrWhiteSpace(xmlPersona) && string.IsNullOrWhiteSpace(candidate.PersonaName))
                candidate.PersonaName = xmlPersona;
        });

        await Task.WhenAll(enrichTasks);

        return candidates
            .OrderByDescending(c => c.MostRecent)
            .ThenByDescending(c => c.Timestamp)
            .ToList();
    }

    public async Task<(string? PersonaName, string? AvatarUrl)> FetchCommunityProfileXmlAsync(string steamId)
    {
        if (string.IsNullOrWhiteSpace(steamId))
            return (null, null);

        if (_profileXmlCache.TryGetValue(steamId, out var cached) && cached.AvatarUrl is not null)
            return cached;

        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(4));
            var url = $"https://steamcommunity.com/profiles/{steamId}/?xml=1";
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return (null, null);

            var xmlText = await resp.Content.ReadAsStringAsync(cts.Token);
            var xdoc = XDocument.Parse(xmlText);
            var profileEl = xdoc.Root;
            if (profileEl is null)
                return (null, null);

            var persona = profileEl.Element("steamID")?.Value?.Trim();
            var avatar = profileEl.Element("avatarFull")?.Value?.Trim()
                         ?? profileEl.Element("avatarMedium")?.Value?.Trim();

            var result = (
                string.IsNullOrWhiteSpace(persona) ? null : persona,
                string.IsNullOrWhiteSpace(avatar) ? null : avatar
            );

            if (result.Item1 is not null || result.Item2 is not null)
                _profileXmlCache[steamId] = result;

            return result;
        }
        catch
        {
            return (null, null);
        }
    }

    public List<GameItem> ScanInstalledGames()
    {
        var steamPath = GetSteamInstallPath();
        if (steamPath is null)
            return [];

        var librarySteamAppsDirs = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var rootSteamApps = Path.Combine(steamPath, "steamapps");
        if (Directory.Exists(rootSteamApps))
            librarySteamAppsDirs.Add(rootSteamApps);

        var libraryFoldersVdf = Path.Combine(rootSteamApps, "libraryfolders.vdf");
        if (File.Exists(libraryFoldersVdf))
        {
            var parsed = VdfTextParser.ParseFile(libraryFoldersVdf);
            var foldersRoot = parsed["libraryfolders"] ?? parsed;
            foreach (var (_, folderNode) in foldersRoot.Children)
            {
                var folderPath = folderNode.Value ?? folderNode.GetString("path");
                if (string.IsNullOrWhiteSpace(folderPath))
                    continue;

                var normalized = folderPath.Replace(@"\\", @"\").Replace('/', Path.DirectorySeparatorChar);
                var appsDir = Path.Combine(normalized, "steamapps");
                if (Directory.Exists(appsDir))
                    librarySteamAppsDirs.Add(appsDir);
            }
        }

        var byAppId = new Dictionary<int, GameItem>();
        foreach (var appsDir in librarySteamAppsDirs)
        {
            IEnumerable<string> manifests;
            try
            {
                manifests = Directory.EnumerateFiles(appsDir, "appmanifest_*.acf");
            }
            catch
            {
                continue;
            }

            foreach (var acfPath in manifests)
            {
                try
                {
                    var root = VdfTextParser.ParseFile(acfPath);
                    var appState = root["AppState"] ?? root;
                    var appId = appState.GetInt("appid", 0);
                    if (appId <= 0 || ExcludedToolAppIds.Contains(appId))
                        continue;

                    var name = appState.GetString("name", $"App {appId}") ?? $"App {appId}";
                    var lastPlayed = appState.GetLong("LastPlayed", 0);

                    byAppId[appId] = new GameItem
                    {
                        AppId = appId,
                        Name = name,
                        PlaytimeMinutes = 0,
                        LastPlayedUnix = lastPlayed
                    };
                }
                catch
                {
                    // Skip malformed manifest
                }
            }
        }

        return byAppId.Values.OrderBy(g => g.Name, StringComparer.OrdinalIgnoreCase).ToList();
    }

    public async Task<List<GameItem>> FetchRemoteOwnedGamesAsync(string steamId, string? steamWebApiKey)
    {
        if (string.IsNullOrWhiteSpace(steamId))
            return [];

        if (!string.IsNullOrWhiteSpace(steamWebApiKey))
        {
            var webApiGames = await TryFetchOwnedGamesViaWebApiAsync(steamId, steamWebApiKey);
            if (webApiGames.Count > 0)
                return webApiGames;
        }

        return await TryFetchOwnedGamesViaCommunityXmlAsync(steamId);
    }

    public async Task<List<GameItem>> LoadMergedLocalGamesAsync(string steamId, string? steamWebApiKey)
    {
        var installed = ScanInstalledGames();
        var remote = await FetchRemoteOwnedGamesAsync(steamId, steamWebApiKey);

        var merged = new Dictionary<int, GameItem>();
        foreach (var g in remote)
        {
            if (g.AppId > 0 && !ExcludedToolAppIds.Contains(g.AppId))
                merged[g.AppId] = g;
        }

        foreach (var local in installed)
        {
            if (merged.TryGetValue(local.AppId, out var existing))
            {
                if (string.IsNullOrWhiteSpace(existing.Name) || existing.Name.StartsWith("App ", StringComparison.Ordinal))
                    existing.Name = local.Name;
                if (local.LastPlayedUnix > existing.LastPlayedUnix)
                    existing.LastPlayedUnix = local.LastPlayedUnix;
            }
            else
            {
                merged[local.AppId] = local;
            }
        }

        // Populate local achievement counts quickly if binary schema + user stats exist on disk
        EnrichGamesWithLocalAchievementCounts(steamId, merged.Values);

        return merged.Values
            .OrderByDescending(g => g.PlaytimeMinutes)
            .ThenBy(g => g.Name, StringComparer.OrdinalIgnoreCase)
            .ToList();
    }

    public void EnrichGamesWithLocalAchievementCounts(string steamId, IEnumerable<GameItem> games)
    {
        var steamPath = GetSteamInstallPath();
        if (steamPath is null || !ulong.TryParse(steamId, out var steamId64))
            return;

        var statsDir = Path.Combine(steamPath, "appcache", "stats");
        if (!Directory.Exists(statsDir))
            return;

        var accountId32 = new SteamID(steamId64).AccountID;
        foreach (var game in games)
        {
            if (game.AchievementsTotal is not null)
                continue;

            var schemaPath = Path.Combine(statsDir, $"UserGameStatsSchema_{game.AppId}.bin");
            if (!File.Exists(schemaPath))
                continue;

            var schema = SamSchemaParser.TryParseSchemaFile(game.AppId, schemaPath, "en-US");
            if (schema is null || schema.Achievements.Count == 0)
                continue;

            game.AchievementsTotal = schema.Achievements.Count;
            var userStatsPath = Path.Combine(statsDir, $"UserGameStats_{accountId32}_{game.AppId}.bin");
            if (File.Exists(userStatsPath))
            {
                var (vals, times) = SamSchemaParser.TryReadLocalUserStatsBin(userStatsPath);
                var unlocked = 0;
                foreach (var ach in schema.Achievements)
                {
                    var uStat = unchecked((uint)ach.StatId);
                    var hasBit = vals.TryGetValue(uStat, out var mask) && (mask & (1u << ach.BitIndex)) != 0;
                    var hasTime = times.TryGetValue((uStat, ach.BitIndex), out var ts) && ts > 0;
                    if (hasBit || hasTime)
                        unlocked++;
                }
                game.AchievementsUnlocked = unlocked;
            }
        }
    }

    public async Task<GameSamData?> TryLoadLocalSamDataAsync(
        string steamId,
        int appId,
        string fallbackGameName,
        string language,
        string? steamWebApiKey)
    {
        var steamPath = GetSteamInstallPath();
        if (steamPath is not null)
        {
            var statsDir = Path.Combine(steamPath, "appcache", "stats");
            var schemaPath = Path.Combine(statsDir, $"UserGameStatsSchema_{appId}.bin");
            var schema = SamSchemaParser.TryParseSchemaFile(appId, schemaPath, language);
            if (schema is not null)
            {
                var statValues = new Dictionary<uint, uint>();
                var unlockTimes = new Dictionary<(uint StatId, int BitIndex), long>();

                if (ulong.TryParse(steamId, out var steamId64))
                {
                    var accountId32 = new SteamID(steamId64).AccountID;
                    var userBinPath = Path.Combine(statsDir, $"UserGameStats_{accountId32}_{appId}.bin");
                    var (diskVals, diskTimes) = SamSchemaParser.TryReadLocalUserStatsBin(userBinPath);
                    foreach (var kv in diskVals)
                        statValues[kv.Key] = kv.Value;
                    foreach (var kv in diskTimes)
                        unlockTimes[kv.Key] = kv.Value;
                }

                // Apply any session overrides in Local Mode
                if (_localStatOverrides.TryGetValue((steamId, appId), out var ovStats))
                {
                    foreach (var kv in ovStats)
                        statValues[kv.Key] = kv.Value;
                }
                if (_localUnlockOverrides.TryGetValue((steamId, appId), out var ovTimes))
                {
                    foreach (var kv in ovTimes)
                    {
                        if (kv.Value <= 0)
                            unlockTimes.Remove(kv.Key);
                        else
                            unlockTimes[kv.Key] = kv.Value;
                    }
                }

                return await _samParser.ComposeSamDataAsync(
                    appId,
                    fallbackGameName,
                    "local_schema",
                    schema,
                    statValues,
                    unlockTimes);
            }
        }

        // Fallback to Steam Web API GetSchemaForGame + GetUserStatsForGame if API key is set
        if (!string.IsNullOrWhiteSpace(steamWebApiKey))
        {
            return await TryLoadWebApiSamDataAsync(steamId, appId, fallbackGameName, language, steamWebApiKey);
        }

        return null;
    }

    public async Task<GameSamData?> ApplyLocalModeAchievementsOverrideAsync(
        string steamId,
        int appId,
        string fallbackGameName,
        string language,
        string? steamWebApiKey,
        IReadOnlyCollection<string> unlockIds,
        IReadOnlyCollection<string> lockIds)
    {
        var current = await TryLoadLocalSamDataAsync(steamId, appId, fallbackGameName, language, steamWebApiKey);
        if (current is null)
            return null;

        var ovStats = _localStatOverrides.GetOrAdd((steamId, appId), _ => new Dictionary<uint, uint>());
        var ovTimes = _localUnlockOverrides.GetOrAdd((steamId, appId), _ => new Dictionary<(uint, int), long>());
        var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();

        // Seed current masks per statId
        foreach (var group in current.Achievements.GroupBy(a => a.StatId))
        {
            var uStatId = unchecked((uint)group.Key);
            if (!ovStats.TryGetValue(uStatId, out var mask))
            {
                mask = 0;
                foreach (var a in group)
                {
                    if (a.Achieved)
                        mask |= 1u << a.BitIndex;
                }
            }

            foreach (var a in group)
            {
                if (unlockIds.Contains(a.Id, StringComparer.OrdinalIgnoreCase))
                {
                    mask |= 1u << a.BitIndex;
                    ovTimes[(uStatId, a.BitIndex)] = nowSec;
                }
                else if (lockIds.Contains(a.Id, StringComparer.OrdinalIgnoreCase))
                {
                    mask &= ~(1u << a.BitIndex);
                    ovTimes[(uStatId, a.BitIndex)] = 0;
                }
            }

            ovStats[uStatId] = mask;
        }

        return await TryLoadLocalSamDataAsync(steamId, appId, fallbackGameName, language, steamWebApiKey);
    }

    public async Task<GameSamData?> ApplyLocalModeStatsOverrideAsync(
        string steamId,
        int appId,
        string fallbackGameName,
        string language,
        string? steamWebApiKey,
        IReadOnlyCollection<SamStatMutation> updates)
    {
        var current = await TryLoadLocalSamDataAsync(steamId, appId, fallbackGameName, language, steamWebApiKey);
        if (current is null)
            return null;

        var ovStats = _localStatOverrides.GetOrAdd((steamId, appId), _ => new Dictionary<uint, uint>());
        foreach (var mut in updates)
        {
            var def = current.Stats.FirstOrDefault(s =>
                string.Equals(s.Id, mut.Id, StringComparison.OrdinalIgnoreCase));
            if (def is null)
                continue;

            var uStatId = unchecked((uint)def.StatNum);
            ovStats[uStatId] = def.Kind == "float"
                ? BitConverter.SingleToUInt32Bits((float)mut.Value)
                : unchecked((uint)(int)Math.Round(mut.Value));
        }

        return await TryLoadLocalSamDataAsync(steamId, appId, fallbackGameName, language, steamWebApiKey);
    }

    private async Task<List<GameItem>> TryFetchOwnedGamesViaWebApiAsync(string steamId, string apiKey)
    {
        var list = new List<GameItem>();
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var url =
                $"https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/?key={Uri.EscapeDataString(apiKey)}&steamid={Uri.EscapeDataString(steamId)}&include_appinfo=1&include_played_free_games=1&format=json";
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return list;

            await using var stream = await resp.Content.ReadAsStreamAsync(cts.Token);
            using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: cts.Token);
            if (doc.RootElement.TryGetProperty("response", out var responseEl) &&
                responseEl.TryGetProperty("games", out var gamesEl) &&
                gamesEl.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in gamesEl.EnumerateArray())
                {
                    if (!item.TryGetProperty("appid", out var idEl) || !idEl.TryGetInt32(out var appId) || appId <= 0)
                        continue;

                    var name = item.TryGetProperty("name", out var nameEl) && nameEl.ValueKind == JsonValueKind.String
                        ? nameEl.GetString() ?? $"App {appId}"
                        : $"App {appId}";

                    var playtime = item.TryGetProperty("playtime_forever", out var ptEl) && ptEl.TryGetInt32(out var pt)
                        ? pt
                        : 0;

                    var lastPlayed = item.TryGetProperty("rtime_last_played", out var lpEl) && lpEl.TryGetInt64(out var lp)
                        ? lp
                        : 0;

                    list.Add(new GameItem
                    {
                        AppId = appId,
                        Name = name,
                        PlaytimeMinutes = playtime,
                        LastPlayedUnix = lastPlayed
                    });
                }
            }
        }
        catch
        {
            // Fall through
        }

        return list;
    }

    private async Task<List<GameItem>> TryFetchOwnedGamesViaCommunityXmlAsync(string steamId)
    {
        var list = new List<GameItem>();
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var url = $"https://steamcommunity.com/profiles/{steamId}/games?tab=all&xml=1";
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return list;

            var body = await resp.Content.ReadAsStringAsync(cts.Token);
            if (string.IsNullOrWhiteSpace(body))
                return list;

            var trimmed = body.TrimStart();
            if (trimmed.StartsWith('<') && !trimmed.StartsWith("<!DOCTYPE html", StringComparison.OrdinalIgnoreCase))
            {
                var xdoc = XDocument.Parse(body);
                var gamesNodes = xdoc.Root?.Element("games")?.Elements("game");
                if (gamesNodes is not null)
                {
                    foreach (var gNode in gamesNodes)
                    {
                        var appIdStr = gNode.Element("appID")?.Value?.Trim();
                        if (!int.TryParse(appIdStr, out var appId) || appId <= 0)
                            continue;

                        var name = gNode.Element("name")?.Value?.Trim() ?? $"App {appId}";
                        var hoursRaw = gNode.Element("hoursOnRecord")?.Value?.Replace(",", "").Trim();
                        var playtimeMinutes = 0;
                        if (!string.IsNullOrEmpty(hoursRaw) &&
                            double.TryParse(hoursRaw, NumberStyles.Float, CultureInfo.InvariantCulture, out var hours))
                        {
                            playtimeMinutes = (int)Math.Round(hours * 60.0);
                        }

                        list.Add(new GameItem
                        {
                            AppId = appId,
                            Name = name,
                            PlaytimeMinutes = playtimeMinutes,
                            LastPlayedUnix = 0
                        });
                    }
                }
            }

            // Secondary check if Steam returned modern HTML with embedded data-profile-gameslist JSON
            if (list.Count == 0 && body.Contains("data-profile-gameslist", StringComparison.OrdinalIgnoreCase))
            {
                var match = Regex.Match(body, @"data-profile-gameslist=""([^""]+)""", RegexOptions.IgnoreCase);
                if (match.Success)
                {
                    var decoded = WebUtility.HtmlDecode(match.Groups[1].Value);
                    using var doc = JsonDocument.Parse(decoded);
                    if (doc.RootElement.TryGetProperty("rgGames", out var rgGames) && rgGames.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var item in rgGames.EnumerateArray())
                        {
                            if (!item.TryGetProperty("appid", out var idEl) || !idEl.TryGetInt32(out var appId) || appId <= 0)
                                continue;

                            var name = item.TryGetProperty("name", out var nEl) && nEl.ValueKind == JsonValueKind.String
                                ? nEl.GetString() ?? $"App {appId}"
                                : $"App {appId}";
                            var pt = item.TryGetProperty("playtime_forever", out var ptEl) && ptEl.TryGetInt32(out var ptv)
                                ? ptv
                                : 0;
                            var lp = item.TryGetProperty("rtime_last_played", out var lpEl) && lpEl.TryGetInt64(out var lpv)
                                ? lpv
                                : 0;

                            list.Add(new GameItem
                            {
                                AppId = appId,
                                Name = name,
                                PlaytimeMinutes = pt,
                                LastPlayedUnix = lp
                            });
                        }
                    }
                }
            }
        }
        catch
        {
            // Non-fatal if profile is private or offline
        }

        return list;
    }

    private async Task<GameSamData?> TryLoadWebApiSamDataAsync(
        string steamId,
        int appId,
        string fallbackGameName,
        string language,
        string apiKey)
    {
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var steamLang = string.Equals(language, "vi-VN", StringComparison.OrdinalIgnoreCase)
                ? "vietnamese"
                : "english";
            var schemaUrl =
                $"https://api.steampowered.com/ISteamUserStats/GetSchemaForGame/v2/?key={Uri.EscapeDataString(apiKey)}&appid={appId}&l={steamLang}";

            using var schemaResp = await _httpClient.GetAsync(schemaUrl, cts.Token);
            if (!schemaResp.IsSuccessStatusCode)
                return null;

            var unlockedMap = new Dictionary<string, (bool Achieved, long UnlockTime)>(StringComparer.OrdinalIgnoreCase);
            var playerAchUrl =
                $"https://api.steampowered.com/ISteamUserStats/GetPlayerAchievements/v1/?key={Uri.EscapeDataString(apiKey)}&steamid={Uri.EscapeDataString(steamId)}&appid={appId}";
            try
            {
                using var playerResp = await _httpClient.GetAsync(playerAchUrl, cts.Token);
                if (playerResp.IsSuccessStatusCode)
                {
                    await using var ps = await playerResp.Content.ReadAsStreamAsync(cts.Token);
                    using var pDoc = await JsonDocument.ParseAsync(ps, cancellationToken: cts.Token);
                    if (pDoc.RootElement.TryGetProperty("playerstats", out var pStats) &&
                        pStats.TryGetProperty("achievements", out var pArr) &&
                        pArr.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var pa in pArr.EnumerateArray())
                        {
                            var apiName = pa.TryGetProperty("apiname", out var an) ? an.GetString() : null;
                            if (string.IsNullOrWhiteSpace(apiName))
                                continue;
                            var ach = pa.TryGetProperty("achieved", out var ac) && ac.TryGetInt32(out var aci) && aci == 1;
                            var ut = pa.TryGetProperty("unlocktime", out var utEl) && utEl.TryGetInt64(out var utl) ? utl : 0;
                            unlockedMap[apiName] = (ach, ut);
                        }
                    }
                }
            }
            catch
            {
                // Ignore if profile stats private
            }

            var globalPercents = await _samParser.GetGlobalAchievementPercentagesAsync(appId);
            await using var ss = await schemaResp.Content.ReadAsStreamAsync(cts.Token);
            using var sDoc = await JsonDocument.ParseAsync(ss, cancellationToken: cts.Token);
            if (!sDoc.RootElement.TryGetProperty("game", out var gameEl))
                return null;

            var gameName = gameEl.TryGetProperty("gameName", out var gnEl) && gnEl.ValueKind == JsonValueKind.String
                ? gnEl.GetString() ?? fallbackGameName
                : fallbackGameName;

            var achievements = new List<AchievementItem>();
            var stats = new List<StatItem>();

            if (gameEl.TryGetProperty("availableGameStats", out var availEl))
            {
                if (availEl.TryGetProperty("achievements", out var achArr) && achArr.ValueKind == JsonValueKind.Array)
                {
                    var idx = 0;
                    foreach (var a in achArr.EnumerateArray())
                    {
                        var id = a.TryGetProperty("name", out var nEl) ? nEl.GetString() ?? string.Empty : string.Empty;
                        if (string.IsNullOrWhiteSpace(id))
                            continue;

                        var disp = a.TryGetProperty("displayName", out var dEl) ? dEl.GetString() ?? id : id;
                        var desc = a.TryGetProperty("description", out var descEl) ? descEl.GetString() ?? string.Empty : string.Empty;
                        var icon = a.TryGetProperty("icon", out var icEl) ? icEl.GetString() ?? string.Empty : string.Empty;
                        var iconGray = a.TryGetProperty("icongray", out var igEl) ? igEl.GetString() ?? icon : icon;
                        var hidden = a.TryGetProperty("hidden", out var hEl) && hEl.TryGetInt32(out var hi) && hi == 1;

                        unlockedMap.TryGetValue(id, out var state);
                        double? pct = globalPercents.TryGetValue(id, out var gp) ? Math.Round(gp, 2) : null;

                        achievements.Add(new AchievementItem
                        {
                            Id = id,
                            BitIndex = idx % 32,
                            StatId = idx / 32,
                            Name = disp,
                            Description = desc,
                            IconUnlocked = icon,
                            IconLocked = iconGray,
                            Achieved = state.Achieved,
                            UnlockTimeUnix = state.Achieved ? state.UnlockTime : 0,
                            GlobalPercent = pct,
                            Hidden = hidden,
                            ProtectedByServer = false
                        });
                        idx++;
                    }
                }

                if (availEl.TryGetProperty("stats", out var statArr) && statArr.ValueKind == JsonValueKind.Array)
                {
                    var sIdx = 1;
                    foreach (var s in statArr.EnumerateArray())
                    {
                        var id = s.TryGetProperty("name", out var nEl) ? nEl.GetString() ?? string.Empty : string.Empty;
                        if (string.IsNullOrWhiteSpace(id))
                            continue;
                        var disp = s.TryGetProperty("displayName", out var dEl) && !string.IsNullOrWhiteSpace(dEl.GetString())
                            ? dEl.GetString()!
                            : id;
                        var defVal = s.TryGetProperty("defaultvalue", out var dvEl) && dvEl.TryGetDouble(out var dvd) ? dvd : 0;

                        stats.Add(new StatItem
                        {
                            Id = id,
                            StatNum = sIdx++,
                            Name = disp,
                            Kind = "int",
                            Value = defVal,
                            IncrementOnly = false,
                            ProtectedByServer = false
                        });
                    }
                }
            }

            return new GameSamData
            {
                AppId = appId,
                GameName = string.IsNullOrWhiteSpace(fallbackGameName) ? gameName : fallbackGameName,
                Achievements = achievements,
                Stats = stats,
                Source = "web_api"
            };
        }
        catch
        {
            return null;
        }
    }
}
