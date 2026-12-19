// Copyright (c) 2026 @uziii2208 — MIT License
// 4-Tier Steam Artwork Resolution Engine:
//   1. SteamKit2 PICS `common` KeyValues (`library_assets_full` / `header_image` + `parent` AppID inheritance)
//   2. Batch Valve `IStoreBrowseService/GetItems/v1` (resolves 2024-2026 SHA-1 hashed `library_capsule.jpg` & `header_alt_assets_*.jpg`)
//   3. Local Steam Client `<SteamPath>\appcache\librarycache` disk artwork reader
//   4. Multi-CDN `HEAD` probe + Test-Server sibling/parent artwork inheritance

using System.Collections.Concurrent;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Text.RegularExpressions;
using SteamKit2;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class CachedArtworkEntry
{
    [JsonPropertyName("coverUrl")]
    public string? CoverUrl { get; set; }

    [JsonPropertyName("headerUrl")]
    public string? HeaderUrl { get; set; }

    [JsonPropertyName("heroUrl")]
    public string? HeroUrl { get; set; }

    [JsonPropertyName("parentAppId")]
    public int ParentAppId { get; set; }

    [JsonPropertyName("checkedAtUnixSec")]
    public long CheckedAtUnixSec { get; set; }
}

public sealed class ArtworkResolverService
{
    private const string StoreAssetsBase = "https://shared.akamai.steamstatic.com/store_item_assets/";
    private static readonly Regex TestServerSuffixRegex = new(
        @"(\s*[-–:]\s*(Public Test|Test Server|Experimental Server|Beta Test|Playtest|PTS|Staging|Technical Test|Test))+$",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private static readonly JsonSerializerOptions JsonOpts = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = false
    };

    private sealed record LocalAppArtworkPaths(
        string? CoverPath,
        string? HeaderPath,
        string? HeroPath,
        long CheckedAtTickMs);

    private readonly HttpClient _httpClient;
    private readonly LocalSteamService _localSteam;
    private readonly string _cacheFilePath;
    private readonly object _fileLock = new();
    private readonly object _steamPathLock = new();
    private readonly ConcurrentDictionary<int, CachedArtworkEntry> _cache = new();
    private readonly ConcurrentDictionary<int, LocalAppArtworkPaths> _localLibraryFileCache = new();

    private string? _cachedLibraryCacheDir;
    private long _libraryCacheDirCheckedAtTickMs;

    public ArtworkResolverService(
        HttpClient httpClient,
        StorageService storage,
        LocalSteamService localSteam)
    {
        _httpClient = httpClient;
        _localSteam = localSteam;
        var cacheDir = Path.Combine(storage.RootDirectory, "cache");
        _cacheFilePath = Path.Combine(cacheDir, "artwork_v3.json");

        try
        {
            var legacyCache = Path.Combine(cacheDir, "artwork_v2.json");
            if (File.Exists(legacyCache))
                File.Delete(legacyCache);
        }
        catch
        {
            // Non-fatal legacy cache cleanup
        }

        LoadCacheFromDisk();
    }

    public CachedArtworkEntry? TryGetCached(int appId) =>
        _cache.TryGetValue(appId, out var entry) ? entry : null;

    public void IngestPicsCommon(int appId, KeyValue common)
    {
        if (appId <= 0 || common == KeyValue.Invalid)
            return;

        var cover = ExtractPicsLibraryAsset(appId, common, "library_capsule")
                    ?? ExtractPicsLocalizedMap(appId, common["small_capsule"]);
        var header = ExtractPicsLibraryAsset(appId, common, "library_header")
                     ?? ExtractPicsLocalizedMap(appId, common["header_image"]);
        var hero = ExtractPicsLibraryAsset(appId, common, "library_hero");
        var parentId = common["parent"].AsInteger(0);

        if (cover is null && header is null && hero is null && parentId <= 0)
            return;

        var existing = _cache.GetOrAdd(appId, _ => new CachedArtworkEntry());
        if (!string.IsNullOrWhiteSpace(cover))
            existing.CoverUrl = cover;
        if (!string.IsNullOrWhiteSpace(header))
            existing.HeaderUrl = header;
        if (!string.IsNullOrWhiteSpace(hero))
            existing.HeroUrl = hero;
        if (parentId > 0)
            existing.ParentAppId = parentId;

        if (existing.CoverUrl is not null || existing.HeaderUrl is not null)
            existing.CheckedAtUnixSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
    }

    public async Task EnrichGamesAsync(IReadOnlyList<GameItem> games)
    {
        if (games.Count == 0)
            return;

        var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var needsLookup = new List<int>();

        foreach (var g in games)
        {
            if (g.AppId <= 0)
                continue;

            if (_cache.TryGetValue(g.AppId, out var hit) &&
                (!string.IsNullOrWhiteSpace(hit.CoverUrl) ||
                 !string.IsNullOrWhiteSpace(hit.HeaderUrl) ||
                 nowSec - hit.CheckedAtUnixSec < 6 * 3600))
            {
                continue;
            }

            needsLookup.Add(g.AppId);
        }

        var dirty = false;

        if (needsLookup.Count > 0)
        {
            var distinctIds = needsLookup.Distinct().ToList();

            // Step 1: Batch query Valve IStoreBrowseService/GetItems/v1 (US context avoids regional omissions)
            var storeTasks = distinctIds
                .Chunk(85)
                .Select(FetchStoreBrowseChunkAsync)
                .ToArray();

            await Task.WhenAll(storeTasks);

            // Step 2: Check remaining unresolved AppIDs against local Steam librarycache or direct CDN HEAD probe
            var stillMissing = distinctIds
                .Where(id => !_cache.TryGetValue(id, out var e) ||
                             (string.IsNullOrWhiteSpace(e.CoverUrl) && string.IsNullOrWhiteSpace(e.HeaderUrl)))
                .ToList();

            if (stillMissing.Count > 0)
            {
                using var throttle = new SemaphoreSlim(8, 8);
                var probeTasks = stillMissing.Select(async appId =>
                {
                    await throttle.WaitAsync();
                    try
                    {
                        await ProbeFallbackArtworkAsync(appId);
                    }
                    finally
                    {
                        throttle.Release();
                    }
                });
                await Task.WhenAll(probeTasks);
            }

            dirty = true;
        }

        // Step 3: Parent AppID or Base-Title Sibling Inheritance for unlisted Test Servers
        var byNormalizedTitle = new Dictionary<string, CachedArtworkEntry>(StringComparer.OrdinalIgnoreCase);
        foreach (var g in games)
        {
            if (_cache.TryGetValue(g.AppId, out var art) &&
                (!string.IsNullOrWhiteSpace(art.CoverUrl) || !string.IsNullOrWhiteSpace(art.HeaderUrl)))
            {
                byNormalizedTitle[NormalizeBaseTitle(g.Name)] = art;
            }
        }

        var unresolvedTestGames = new List<(GameItem Game, string BaseTitle)>();
        foreach (var g in games)
        {
            _cache.TryGetValue(g.AppId, out var entry);
            var hasAny = entry is not null &&
                         (!string.IsNullOrWhiteSpace(entry.CoverUrl) || !string.IsNullOrWhiteSpace(entry.HeaderUrl));
            if (hasAny)
                continue;

            // Check PICS parent AppID first
            if (entry is { ParentAppId: > 0 } &&
                _cache.TryGetValue(entry.ParentAppId, out var parentArt) &&
                (!string.IsNullOrWhiteSpace(parentArt.CoverUrl) || !string.IsNullOrWhiteSpace(parentArt.HeaderUrl)))
            {
                CopyArtwork(entry, parentArt);
                dirty = true;
                continue;
            }

            var stripped = TestServerSuffixRegex.Replace(g.Name ?? string.Empty, string.Empty).Trim();
            if (!string.IsNullOrWhiteSpace(stripped) &&
                !string.Equals(stripped, g.Name, StringComparison.OrdinalIgnoreCase))
            {
                var normBase = NormalizeBaseTitle(stripped);
                if (byNormalizedTitle.TryGetValue(normBase, out var siblingArt))
                {
                    var target = _cache.GetOrAdd(g.AppId, _ => new CachedArtworkEntry());
                    CopyArtwork(target, siblingArt);
                    target.CheckedAtUnixSec = nowSec;
                    dirty = true;
                }
                else
                {
                    unresolvedTestGames.Add((g, stripped));
                }
            }
        }

        // Step 3b: If a Test Server's base game isn't in the user's library (e.g. Paladins / Dark and Darker),
        // look up the base title on Steam Store Search API once to inherit its official artwork!
        if (unresolvedTestGames.Count > 0)
        {
            var parentIdsToFetch = new Dictionary<int, int>(); // testAppId -> parentAppId
            foreach (var (testGame, baseTitle) in unresolvedTestGames.Take(12))
            {
                var foundParentId = await TrySearchStoreAppIdByNameAsync(baseTitle);
                if (foundParentId > 0)
                {
                    parentIdsToFetch[testGame.AppId] = foundParentId;
                }
            }

            if (parentIdsToFetch.Count > 0)
            {
                await FetchStoreBrowseChunkAsync(parentIdsToFetch.Values.Distinct().ToArray());
                foreach (var (testAppId, parentAppId) in parentIdsToFetch)
                {
                    if (_cache.TryGetValue(parentAppId, out var pArt) &&
                        (!string.IsNullOrWhiteSpace(pArt.CoverUrl) || !string.IsNullOrWhiteSpace(pArt.HeaderUrl)))
                    {
                        var target = _cache.GetOrAdd(testAppId, _ => new CachedArtworkEntry());
                        target.ParentAppId = parentAppId;
                        CopyArtwork(target, pArt);
                        target.CheckedAtUnixSec = nowSec;
                        dirty = true;
                    }
                }
            }
        }

        // Step 4: Stamp resolved URLs onto every GameItem
        foreach (var g in games)
        {
            if (_cache.TryGetValue(g.AppId, out var resolved))
            {
                g.CoverUrl = resolved.CoverUrl ?? resolved.HeaderUrl;
                g.HeaderUrl = resolved.HeaderUrl ?? resolved.CoverUrl;
                g.HeroUrl = resolved.HeroUrl ?? resolved.HeaderUrl ?? resolved.CoverUrl;
            }
        }

        if (dirty)
        {
            SaveCacheToDisk();
        }
    }

    public async Task<(string? LocalFilePath, string? RedirectUrl)> ResolveArtEndpointAsync(int appId, string kind)
    {
        var normalizedKind = (kind ?? "cover").Trim().ToLowerInvariant();

        // 1. Check local Steam Client disk librarycache first (ultra-fast & offline-capable)
        var localFile = TryFindLocalLibraryCacheFile(appId, normalizedKind);
        if (localFile is not null)
            return (localFile, null);

        // 2. Check memory/disk cache
        if (!_cache.TryGetValue(appId, out var entry) ||
            (string.IsNullOrWhiteSpace(entry.CoverUrl) && string.IsNullOrWhiteSpace(entry.HeaderUrl)))
        {
            await FetchStoreBrowseChunkAsync([appId]);
            if (!_cache.TryGetValue(appId, out entry) ||
                (string.IsNullOrWhiteSpace(entry.CoverUrl) && string.IsNullOrWhiteSpace(entry.HeaderUrl)))
            {
                await ProbeFallbackArtworkAsync(appId);
                _cache.TryGetValue(appId, out entry);
                SaveCacheToDisk();
            }
        }

        if (entry is not null)
        {
            var url = normalizedKind switch
            {
                "header" or "banner" => entry.HeaderUrl ?? entry.CoverUrl,
                "hero" => entry.HeroUrl ?? entry.HeaderUrl ?? entry.CoverUrl,
                _ => entry.CoverUrl ?? entry.HeaderUrl
            };

            if (!string.IsNullOrWhiteSpace(url) && url.StartsWith("http", StringComparison.OrdinalIgnoreCase))
                return (null, url);
        }

        return (null, null);
    }

    public string? TryFindLocalLibraryCacheFile(int appId, string kind)
    {
        if (appId <= 0)
            return null;

        var normalizedKind = (kind ?? "cover").Trim().ToLowerInvariant();
        var now = Environment.TickCount64;

        if (!_localLibraryFileCache.TryGetValue(appId, out var paths) ||
            now - paths.CheckedAtTickMs >= 300_000L)
        {
            paths = ResolveLocalAppArtworkPaths(appId, now);
            _localLibraryFileCache[appId] = paths;
        }

        return normalizedKind switch
        {
            "header" or "banner" => paths.HeaderPath,
            "hero" => paths.HeroPath,
            _ => paths.CoverPath
        };
    }

    private string? GetLibraryCacheDirectory()
    {
        var now = Environment.TickCount64;
        lock (_steamPathLock)
        {
            if (_libraryCacheDirCheckedAtTickMs != 0 && now - _libraryCacheDirCheckedAtTickMs < 60_000L)
            {
                return _cachedLibraryCacheDir;
            }
        }

        var steamPath = _localSteam.GetSteamInstallPath();
        string? resolvedDir = null;
        if (!string.IsNullOrWhiteSpace(steamPath))
        {
            var candidate = Path.Combine(steamPath, "appcache", "librarycache");
            if (Directory.Exists(candidate))
                resolvedDir = candidate;
        }

        lock (_steamPathLock)
        {
            _cachedLibraryCacheDir = resolvedDir;
            _libraryCacheDirCheckedAtTickMs = Environment.TickCount64;
        }

        return resolvedDir;
    }

    private LocalAppArtworkPaths ResolveLocalAppArtworkPaths(int appId, long nowTickMs)
    {
        var libCacheDir = GetLibraryCacheDirectory();
        if (libCacheDir is null)
            return new LocalAppArtworkPaths(null, null, null, nowTickMs);

        string? coverPath = null;
        string? headerPath = null;
        string? heroPath = null;

        // Modern Steam Client layout: appcache/librarycache/{appId}/**/{filename} (enumerated once per appId)
        var perAppDir = Path.Combine(libCacheDir, appId.ToString());
        if (Directory.Exists(perAppDir))
        {
            try
            {
                var byFileName = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                foreach (var file in Directory.EnumerateFiles(perAppDir, "*.*", SearchOption.AllDirectories))
                {
                    var name = Path.GetFileName(file);
                    if (!string.IsNullOrEmpty(name))
                        byFileName.TryAdd(name, file);
                }

                coverPath = PickFirstMatch(byFileName, ["library_600x900.jpg", "library_capsule.jpg", "library_capsule_2x.jpg", "header.jpg"]);
                headerPath = PickFirstMatch(byFileName, ["header.jpg", "library_header.jpg", "library_600x900.jpg", "library_capsule.jpg"]);
                heroPath = PickFirstMatch(byFileName, ["library_hero.jpg", "library_hero_2x.jpg", "header.jpg", "library_600x900.jpg"]);
            }
            catch
            {
                // Ignore IO access errors
            }
        }

        // Legacy Steam Client flat layout: appcache/librarycache/{appId}_library_600x900.jpg
        coverPath ??= PickFirstExistingFlat(libCacheDir, [$"{appId}_library_600x900.jpg", $"{appId}_header.jpg"]);
        headerPath ??= PickFirstExistingFlat(libCacheDir, [$"{appId}_header.jpg", $"{appId}_library_600x900.jpg"]);
        heroPath ??= PickFirstExistingFlat(libCacheDir, [$"{appId}_library_hero.jpg", $"{appId}_header.jpg"]);

        return new LocalAppArtworkPaths(coverPath, headerPath, heroPath, nowTickMs);
    }

    private static string? PickFirstMatch(Dictionary<string, string> byFileName, ReadOnlySpan<string> preferredNames)
    {
        foreach (var name in preferredNames)
        {
            if (byFileName.TryGetValue(name, out var path))
                return path;
        }
        return null;
    }

    private static string? PickFirstExistingFlat(string libCacheDir, ReadOnlySpan<string> flatCandidates)
    {
        foreach (var flat in flatCandidates)
        {
            var full = Path.Combine(libCacheDir, flat);
            if (File.Exists(full))
                return full;
        }
        return null;
    }

    private async Task FetchStoreBrowseChunkAsync(int[] appIds)
    {
        if (appIds.Length == 0)
            return;

        try
        {
            var idsArray = string.Join(",", appIds.Select(id => $"{{\"appid\":{id}}}"));
            var inputJson =
                $"{{\"ids\":[{idsArray}],\"context\":{{\"country_code\":\"US\",\"language\":\"english\"}},\"data_request\":{{\"include_assets\":true}}}}";
            var url =
                $"https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={Uri.EscapeDataString(inputJson)}";

            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(12));
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return;

            await using var stream = await resp.Content.ReadAsStreamAsync(cts.Token);
            using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: cts.Token);
            if (!doc.RootElement.TryGetProperty("response", out var respEl) ||
                !respEl.TryGetProperty("store_items", out var itemsEl) ||
                itemsEl.ValueKind != JsonValueKind.Array)
            {
                return;
            }

            var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            foreach (var item in itemsEl.EnumerateArray())
            {
                if (!item.TryGetProperty("appid", out var idEl) || !idEl.TryGetInt32(out var appId) || appId <= 0)
                    continue;

                if (!item.TryGetProperty("assets", out var assetsEl) || assetsEl.ValueKind != JsonValueKind.Object)
                    continue;

                var fmt = GetJsonString(assetsEl, "asset_url_format") ?? $"steam/apps/{appId}/${{FILENAME}}";
                var libCap = GetJsonString(assetsEl, "library_capsule");
                var libCap2x = GetJsonString(assetsEl, "library_capsule_2x");
                var header = GetJsonString(assetsEl, "header");
                var mainCap = GetJsonString(assetsEl, "main_capsule");
                var smallCap = GetJsonString(assetsEl, "small_capsule");
                var hero = GetJsonString(assetsEl, "library_hero");
                var hero2x = GetJsonString(assetsEl, "library_hero_2x");

                var coverRel = libCap ?? libCap2x ?? mainCap ?? header;
                var headerRel = header ?? mainCap ?? smallCap ?? libCap;
                var heroRel = hero ?? hero2x ?? mainCap ?? header;

                if (coverRel is null && headerRel is null && heroRel is null)
                    continue;

                var entry = _cache.GetOrAdd(appId, _ => new CachedArtworkEntry());
                if (coverRel is not null)
                    entry.CoverUrl = BuildStoreAssetUrl(fmt, coverRel);
                if (headerRel is not null)
                    entry.HeaderUrl = BuildStoreAssetUrl(fmt, headerRel);
                if (heroRel is not null)
                    entry.HeroUrl = BuildStoreAssetUrl(fmt, heroRel);
                entry.CheckedAtUnixSec = nowSec;
            }
        }
        catch
        {
            // Non-fatal network fallback
        }
    }

    private async Task ProbeFallbackArtworkAsync(int appId)
    {
        var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var entry = _cache.GetOrAdd(appId, _ => new CachedArtworkEntry());

        // Check local Steam disk cache first
        var localCover = TryFindLocalLibraryCacheFile(appId, "cover");
        var localHeader = TryFindLocalLibraryCacheFile(appId, "header");
        var localHero = TryFindLocalLibraryCacheFile(appId, "hero");

        if (localCover is not null)
            entry.CoverUrl ??= $"/api/art/{appId}/cover";
        if (localHeader is not null)
            entry.HeaderUrl ??= $"/api/art/{appId}/header";
        if (localHero is not null)
            entry.HeroUrl ??= $"/api/art/{appId}/hero";

        if (entry.CoverUrl is not null && entry.HeaderUrl is not null)
        {
            entry.CheckedAtUnixSec = nowSec;
            return;
        }

        // Probe legacy un-hashed CDN files
        var coverUrl = $"{StoreAssetsBase}steam/apps/{appId}/library_600x900.jpg";
        var headerUrl = $"{StoreAssetsBase}steam/apps/{appId}/header.jpg";
        var mainUrl = $"{StoreAssetsBase}steam/apps/{appId}/capsule_616x353.jpg";
        var heroUrl = $"{StoreAssetsBase}steam/apps/{appId}/library_hero.jpg";

        var coverOkTask = HeadExistsAsync(coverUrl);
        var headerOkTask = HeadExistsAsync(headerUrl);
        await Task.WhenAll(coverOkTask, headerOkTask);

        if (await coverOkTask)
            entry.CoverUrl ??= coverUrl;

        if (await headerOkTask)
        {
            entry.HeaderUrl ??= headerUrl;
            entry.CoverUrl ??= headerUrl;
        }
        else if (await HeadExistsAsync(mainUrl))
        {
            entry.HeaderUrl ??= mainUrl;
            entry.CoverUrl ??= mainUrl;
        }

        if (entry.HeroUrl is null && (entry.CoverUrl is not null || entry.HeaderUrl is not null))
        {
            entry.HeroUrl = await HeadExistsAsync(heroUrl)
                ? heroUrl
                : (entry.HeaderUrl ?? entry.CoverUrl);
        }

        entry.CheckedAtUnixSec = nowSec;
    }

    private async Task<int> TrySearchStoreAppIdByNameAsync(string baseTitle)
    {
        try
        {
            var url =
                $"https://store.steampowered.com/api/storesearch/?term={Uri.EscapeDataString(baseTitle)}&l=english&cc=US";
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return 0;

            await using var stream = await resp.Content.ReadAsStreamAsync(cts.Token);
            using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: cts.Token);
            if (!doc.RootElement.TryGetProperty("items", out var items) || items.ValueKind != JsonValueKind.Array)
                return 0;

            var targetNorm = NormalizeBaseTitle(baseTitle);
            foreach (var it in items.EnumerateArray())
            {
                var name = GetJsonString(it, "name");
                if (name is not null &&
                    it.TryGetProperty("id", out var idEl) &&
                    idEl.TryGetInt32(out var id) &&
                    id > 0 &&
                    NormalizeBaseTitle(name) == targetNorm)
                {
                    return id;
                }
            }

            // Fallback to first search hit if prefix matches closely
            if (items.GetArrayLength() > 0)
            {
                var first = items[0];
                if (first.TryGetProperty("id", out var fId) && fId.TryGetInt32(out var idVal) && idVal > 0)
                    return idVal;
            }
        }
        catch
        {
            // Ignore search errors
        }

        return 0;
    }

    private async Task<bool> HeadExistsAsync(string url)
    {
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(3.5));
            using var req = new HttpRequestMessage(HttpMethod.Head, url);
            using var resp = await _httpClient.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, cts.Token);
            return resp.IsSuccessStatusCode;
        }
        catch
        {
            return false;
        }
    }

    private static string BuildStoreAssetUrl(string format, string relativePath)
    {
        if (relativePath.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
            relativePath.StartsWith("https://", StringComparison.OrdinalIgnoreCase))
        {
            return relativePath;
        }

        var substituted = format.Contains("${FILENAME}", StringComparison.Ordinal)
            ? format.Replace("${FILENAME}", relativePath.TrimStart('/'))
            : $"steam/apps/{relativePath.TrimStart('/')}";

        return $"{StoreAssetsBase}{substituted.TrimStart('/')}";
    }

    private static string? ExtractPicsLibraryAsset(int appId, KeyValue common, string nodeKey)
    {
        var full = common["library_assets_full"][nodeKey];
        if (full != KeyValue.Invalid)
        {
            var img = ExtractPicsLocalizedMap(appId, full["image"])
                      ?? ExtractPicsLocalizedMap(appId, full["image2x"]);
            if (img is not null)
                return img;
        }

        var legacyVal = common["library_assets"][nodeKey].AsString();
        return !string.IsNullOrWhiteSpace(legacyVal)
            ? NormalizePicsRelativeUrl(appId, legacyVal)
            : null;
    }

    private static string? ExtractPicsLocalizedMap(int appId, KeyValue node)
    {
        if (node == KeyValue.Invalid)
            return null;

        var direct = node.AsString();
        if (!string.IsNullOrWhiteSpace(direct) && node.Children.Count == 0)
            return NormalizePicsRelativeUrl(appId, direct);

        var preferred = node["english"].AsString()
                        ?? node["vietnamese"].AsString()
                        ?? node.Children.Select(c => c.AsString()).FirstOrDefault(s => !string.IsNullOrWhiteSpace(s));

        return !string.IsNullOrWhiteSpace(preferred)
            ? NormalizePicsRelativeUrl(appId, preferred)
            : null;
    }

    private static string NormalizePicsRelativeUrl(int appId, string raw)
    {
        var trimmed = raw.Trim();
        if (trimmed.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
            trimmed.StartsWith("https://", StringComparison.OrdinalIgnoreCase))
        {
            return trimmed;
        }

        return $"{StoreAssetsBase}steam/apps/{appId}/{trimmed.TrimStart('/')}";
    }

    private static string? GetJsonString(JsonElement obj, string prop) =>
        obj.TryGetProperty(prop, out var el) && el.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(el.GetString())
            ? el.GetString()
            : null;

    private static string NormalizeBaseTitle(string? title)
    {
        if (string.IsNullOrWhiteSpace(title))
            return string.Empty;

        var sb = new StringBuilder(title.Length);
        foreach (var ch in title)
        {
            if (char.IsLetterOrDigit(ch))
                sb.Append(char.ToLowerInvariant(ch));
        }
        return sb.ToString();
    }

    private static void CopyArtwork(CachedArtworkEntry target, CachedArtworkEntry source)
    {
        target.CoverUrl ??= source.CoverUrl;
        target.HeaderUrl ??= source.HeaderUrl;
        target.HeroUrl ??= source.HeroUrl;
    }

    private void LoadCacheFromDisk()
    {
        if (!File.Exists(_cacheFilePath))
            return;

        try
        {
            using var fs = new FileStream(_cacheFilePath, FileMode.Open, FileAccess.Read, FileShare.Read, bufferSize: 16384);
            var parsed = JsonSerializer.Deserialize<Dictionary<int, CachedArtworkEntry>>(fs, JsonOpts);
            if (parsed is null)
                return;

            foreach (var (k, v) in parsed)
                _cache[k] = v;
        }
        catch
        {
            // Start fresh on malformed cache
        }
    }

    private void SaveCacheToDisk()
    {
        try
        {
            lock (_fileLock)
            {
                var snapshot = _cache.ToDictionary(kv => kv.Key, kv => kv.Value);
                var tmp = $"{_cacheFilePath}.{Guid.NewGuid():N}.tmp";
                using (var fs = new FileStream(tmp, FileMode.Create, FileAccess.Write, FileShare.None, bufferSize: 16384))
                {
                    JsonSerializer.Serialize(fs, snapshot, JsonOpts);
                }
                File.Move(tmp, _cacheFilePath, overwrite: true);
            }
        }
        catch
        {
            // Ignore transient disk write contention
        }
    }
}
