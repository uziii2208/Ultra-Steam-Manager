// Copyright (c) 2026 @uziii2208 — MIT License
// Live Steam 100%-OFF Free-to-Keep Giveaway Events & Trending Free Releases Scanner

using System.Text.Json;
using System.Text.RegularExpressions;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class FreeGamesService
{
    private const string StoreAssetsBase = "https://shared.akamai.steamstatic.com/store_item_assets/";
    private static readonly Regex AppIdFromUrlRegex = new(@"/steam/apps/(\d+)/", RegexOptions.IgnoreCase | RegexOptions.Compiled);
    private static readonly TimeSpan CacheTtl = TimeSpan.FromMinutes(15);

    private readonly HttpClient _httpClient;
    private readonly SemaphoreSlim _gate = new(1, 1);
    private FreeSteamEventsCatalog? _cachedCatalog;
    private string _cachedLanguage = string.Empty;
    private DateTimeOffset _lastFetchedAt = DateTimeOffset.MinValue;

    public FreeGamesService(HttpClient httpClient)
    {
        _httpClient = httpClient;
    }

    public int CachedGiveawayCount => _cachedCatalog?.Giveaways.Count ?? 0;

    public async Task<FreeSteamEventsCatalog> GetFreeEventsAsync(string language, bool forceRefresh = false)
    {
        var steamLang = string.Equals(language, "en-US", StringComparison.OrdinalIgnoreCase)
            ? "english"
            : "vietnamese";

        if (!forceRefresh &&
            _cachedCatalog is not null &&
            _cachedLanguage == steamLang &&
            DateTimeOffset.UtcNow - _lastFetchedAt < CacheTtl)
        {
            return _cachedCatalog;
        }

        await _gate.WaitAsync();
        try
        {
            if (!forceRefresh &&
                _cachedCatalog is not null &&
                _cachedLanguage == steamLang &&
                DateTimeOffset.UtcNow - _lastFetchedAt < CacheTtl)
            {
                return _cachedCatalog;
            }

            // 1. Query 100%-OFF Paid->Free Giveaways across both VN and US storefronts so no giveaway is missed
            var vnGiveawaysTask = FetchSearchAppIdsAsync(
                $"https://store.steampowered.com/search/results/?maxprice=free&specials=1&ndl=1&cc=VN&l={steamLang}&json=1");
            var usGiveawaysTask = FetchSearchAppIdsAsync(
                $"https://store.steampowered.com/search/results/?maxprice=free&specials=1&ndl=1&cc=US&l=english&json=1");

            // 2. Query Trending New Free Games & Seasonal Events on Steam
            var trendingTask = FetchSearchAppIdsAsync(
                $"https://store.steampowered.com/search/results/?maxprice=free&filter=popularnew&category1=998&ndl=1&cc=VN&l={steamLang}&json=1");

            await Task.WhenAll(vnGiveawaysTask, usGiveawaysTask, trendingTask);

            var giveawayIds = vnGiveawaysTask.Result
                .Concat(usGiveawaysTask.Result)
                .Distinct()
                .ToList();
            var giveawaySet = giveawayIds.ToHashSet();

            var trendingIds = trendingTask.Result
                .Where(id => !giveawaySet.Contains(id))
                .Distinct()
                .Take(12)
                .ToList();

            var allIds = giveawayIds.Concat(trendingIds).Distinct().ToArray();
            var detailsById = await FetchStoreItemsMetadataAsync(allIds, steamLang);

            // If any US-only giveaway wasn't visible in VN country context, fetch it in US context
            var missingGiveaways = giveawayIds.Where(id => !detailsById.ContainsKey(id)).ToArray();
            if (missingGiveaways.Length > 0)
            {
                var usDetails = await FetchStoreItemsMetadataAsync(missingGiveaways, steamLang, countryCode: "US");
                foreach (var (k, v) in usDetails)
                    detailsById[k] = v;
            }

            var giveaways = new List<FreeSteamDealItem>();
            foreach (var id in giveawayIds)
            {
                if (detailsById.TryGetValue(id, out var item))
                {
                    item.Kind = "giveaway";
                    if (item.DiscountPct <= 0)
                        item.DiscountPct = 100;
                    giveaways.Add(item);
                }
            }

            var trending = new List<FreeSteamDealItem>();
            foreach (var id in trendingIds)
            {
                if (detailsById.TryGetValue(id, out var item))
                {
                    item.Kind = "free_popular";
                    trending.Add(item);
                }
            }

            var catalog = new FreeSteamEventsCatalog
            {
                FetchedAtUnixMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),
                Giveaways = giveaways,
                TrendingFree = trending
            };

            _cachedCatalog = catalog;
            _cachedLanguage = steamLang;
            _lastFetchedAt = DateTimeOffset.UtcNow;
            return catalog;
        }
        finally
        {
            _gate.Release();
        }
    }

    private async Task<List<int>> FetchSearchAppIdsAsync(string url)
    {
        var ids = new List<int>();
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return ids;

            await using var stream = await resp.Content.ReadAsStreamAsync(cts.Token);
            using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: cts.Token);
            if (!doc.RootElement.TryGetProperty("items", out var itemsEl) || itemsEl.ValueKind != JsonValueKind.Array)
                return ids;

            foreach (var it in itemsEl.EnumerateArray())
            {
                var logo = it.TryGetProperty("logo", out var lEl) && lEl.ValueKind == JsonValueKind.String
                    ? lEl.GetString()
                    : null;
                if (string.IsNullOrWhiteSpace(logo))
                    continue;

                var match = AppIdFromUrlRegex.Match(logo);
                if (match.Success && int.TryParse(match.Groups[1].Value, out var appId) && appId > 0)
                {
                    ids.Add(appId);
                }
            }
        }
        catch
        {
            // Non-fatal
        }

        return ids;
    }

    private async Task<Dictionary<int, FreeSteamDealItem>> FetchStoreItemsMetadataAsync(
        int[] appIds,
        string steamLang,
        string countryCode = "VN")
    {
        var map = new Dictionary<int, FreeSteamDealItem>();
        if (appIds.Length == 0)
            return map;

        try
        {
            var idsJson = string.Join(",", appIds.Select(id => $"{{\"appid\":{id}}}"));
            var inputJson =
                $"{{\"ids\":[{idsJson}],\"context\":{{\"country_code\":\"{countryCode}\",\"language\":\"{steamLang}\"}},\"data_request\":{{\"include_assets\":true,\"include_basic_info\":true,\"include_release\":true}}}}";
            var url =
                $"https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={Uri.EscapeDataString(inputJson)}";

            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(12));
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (!resp.IsSuccessStatusCode)
                return map;

            await using var stream = await resp.Content.ReadAsStreamAsync(cts.Token);
            using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: cts.Token);
            if (!doc.RootElement.TryGetProperty("response", out var respEl) ||
                !respEl.TryGetProperty("store_items", out var itemsEl) ||
                itemsEl.ValueKind != JsonValueKind.Array)
            {
                return map;
            }

            foreach (var item in itemsEl.EnumerateArray())
            {
                if (!item.TryGetProperty("appid", out var idEl) || !idEl.TryGetInt32(out var appId) || appId <= 0)
                    continue;

                var name = GetStr(item, "name") ?? $"Steam App #{appId}";
                var itemTypeInt = item.TryGetProperty("type", out var tEl) && tEl.TryGetInt32(out var tv) ? tv : 0;
                var typeLabel = itemTypeInt == 4 ? "DLC / Gói mở rộng" : "Game";

                int? parentAppId = null;
                if (item.TryGetProperty("related_items", out var relEl) &&
                    relEl.ValueKind == JsonValueKind.Object &&
                    relEl.TryGetProperty("parent_appid", out var pEl) &&
                    pEl.TryGetInt32(out var pid) &&
                    pid > 0)
                {
                    parentAppId = pid;
                }

                var shortDesc = string.Empty;
                var publisher = string.Empty;
                if (item.TryGetProperty("basic_info", out var basicEl) && basicEl.ValueKind == JsonValueKind.Object)
                {
                    shortDesc = GetStr(basicEl, "short_description") ?? string.Empty;
                    if (basicEl.TryGetProperty("publishers", out var pubs) &&
                        pubs.ValueKind == JsonValueKind.Array &&
                        pubs.GetArrayLength() > 0)
                    {
                        publisher = GetStr(pubs[0], "name") ?? string.Empty;
                    }
                    else if (basicEl.TryGetProperty("developers", out var devs) &&
                             devs.ValueKind == JsonValueKind.Array &&
                             devs.GetArrayLength() > 0)
                    {
                        publisher = GetStr(devs[0], "name") ?? string.Empty;
                    }
                }

                string? headerUrl = null;
                string? coverUrl = null;
                if (item.TryGetProperty("assets", out var assetsEl) && assetsEl.ValueKind == JsonValueKind.Object)
                {
                    var fmt = GetStr(assetsEl, "asset_url_format") ?? $"steam/apps/{appId}/${{FILENAME}}";
                    var headerRel = GetStr(assetsEl, "header") ?? GetStr(assetsEl, "main_capsule") ?? GetStr(assetsEl, "small_capsule");
                    var coverRel = GetStr(assetsEl, "library_capsule") ?? GetStr(assetsEl, "library_capsule_2x") ?? headerRel;
                    if (headerRel is not null)
                        headerUrl = BuildAssetUrl(fmt, headerRel);
                    if (coverRel is not null)
                        coverUrl = BuildAssetUrl(fmt, coverRel);
                }

                int? packageId = null;
                string? origPrice = null;
                var finalPrice = steamLang == "vietnamese" ? "Miễn phí" : "Free";
                var discountPct = 0;
                long? endsUnix = null;

                if (item.TryGetProperty("best_purchase_option", out var bpo) && bpo.ValueKind == JsonValueKind.Object)
                {
                    if (bpo.TryGetProperty("packageid", out var pkgEl) && pkgEl.TryGetInt32(out var pkgVal) && pkgVal > 0)
                        packageId = pkgVal;

                    origPrice = GetStr(bpo, "formatted_original_price");
                    finalPrice = GetStr(bpo, "formatted_final_price") ?? finalPrice;
                    if (bpo.TryGetProperty("discount_pct", out var dEl) && dEl.TryGetInt32(out var dVal))
                        discountPct = dVal;
                    if (bpo.TryGetProperty("free_to_keep_ends", out var endEl) && endEl.TryGetInt64(out var endVal) && endVal > 0)
                        endsUnix = endVal;
                }

                map[appId] = new FreeSteamDealItem
                {
                    AppId = appId,
                    PackageId = packageId,
                    ParentAppId = parentAppId,
                    Name = name,
                    ItemTypeLabel = typeLabel,
                    ShortDescription = shortDesc,
                    Publisher = publisher,
                    OriginalPriceFormatted = origPrice,
                    FinalPriceFormatted = finalPrice,
                    DiscountPct = discountPct,
                    FreeToKeepEndsUnix = endsUnix,
                    HeaderUrl = headerUrl,
                    CoverUrl = coverUrl,
                    StoreUrl = $"https://store.steampowered.com/app/{appId}"
                };
            }
        }
        catch
        {
            // Non-fatal
        }

        return map;
    }

    private static string BuildAssetUrl(string format, string relativePath)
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

    private static string? GetStr(JsonElement obj, string prop) =>
        obj.TryGetProperty(prop, out var el) && el.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(el.GetString())
            ? el.GetString()
            : null;
}
