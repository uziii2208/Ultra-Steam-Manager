// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room Steam Binary Stats Schema & Global Percentage Parser

using System.Collections.Concurrent;
using System.Globalization;
using System.Text.Json;
using SteamKit2;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class ParsedSamSchema
{
    public string GameName { get; init; } = string.Empty;
    public List<AchievementSchemaEntry> Achievements { get; init; } = [];
    public List<StatSchemaEntry> Stats { get; init; } = [];
}

public sealed class AchievementSchemaEntry
{
    public string Id { get; init; } = string.Empty;
    public int StatId { get; init; }
    public int BitIndex { get; init; }
    public string Name { get; init; } = string.Empty;
    public string Description { get; init; } = string.Empty;
    public string IconUnlocked { get; init; } = string.Empty;
    public string IconLocked { get; init; } = string.Empty;
    public bool Hidden { get; init; }
    public bool ProtectedByServer { get; init; }
}

public sealed class StatSchemaEntry
{
    public string Id { get; init; } = string.Empty;
    public int StatNum { get; init; }
    public string Name { get; init; } = string.Empty;
    public string Kind { get; init; } = "int";
    public double DefaultValue { get; init; }
    public bool IncrementOnly { get; init; }
    public bool ProtectedByServer { get; init; }
}

public sealed class SamSchemaParser
{
    private readonly HttpClient _httpClient;
    private readonly ConcurrentDictionary<int, Dictionary<string, double>> _globalPercentCache = new();

    public SamSchemaParser(HttpClient httpClient)
    {
        _httpClient = httpClient;
    }

    public static ParsedSamSchema? TryParseSchemaBytes(int appId, byte[] schemaBytes, string language)
    {
        if (schemaBytes is null || schemaBytes.Length == 0)
            return null;

        using var ms = new MemoryStream(schemaBytes, writable: false);
        return TryParseSchemaStream(appId, ms, language);
    }

    public static ParsedSamSchema? TryParseSchemaFile(int appId, string filePath, string language)
    {
        if (!File.Exists(filePath))
            return null;

        try
        {
            using var fs = File.OpenRead(filePath);
            return TryParseSchemaStream(appId, fs, language);
        }
        catch
        {
            return null;
        }
    }

    public static ParsedSamSchema? TryParseSchemaStream(int appId, Stream stream, string language)
    {
        var kv = new KeyValue();
        if (!kv.TryReadAsBinary(stream))
            return null;

        var gameName = kv["gamename"].AsString() ?? string.Empty;
        var statsRoot = kv["stats"];
        if (statsRoot == KeyValue.Invalid || statsRoot.Children.Count == 0)
        {
            return new ParsedSamSchema { GameName = gameName };
        }

        var achievements = new List<AchievementSchemaEntry>();
        var stats = new List<StatSchemaEntry>();

        foreach (var statKv in statsRoot.Children)
        {
            var statId = ParseKeyValueInt(statKv["id"], ParseStringInt(statKv.Name, -1));
            if (statId < 0)
                continue;

            var rawType = (statKv["type"].AsString() ?? statKv["type_int"].AsString() ?? string.Empty).Trim();
            var bitsNode = statKv["bits"];
            var isAchievementBlock =
                rawType == "4" ||
                string.Equals(rawType, "ACHIEVEMENTS", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(rawType, "ACHIEVEMENT", StringComparison.OrdinalIgnoreCase) ||
                (bitsNode != KeyValue.Invalid && bitsNode.Children.Count > 0);

            var blockPermission = ParseKeyValueInt(statKv["permission"], 0);

            if (isAchievementBlock)
            {
                if (bitsNode == KeyValue.Invalid)
                    continue;

                foreach (var bitKv in bitsNode.Children)
                {
                    var bitIndex = ParseKeyValueInt(bitKv["bit"], ParseStringInt(bitKv.Name, -1));
                    if (bitIndex is < 0 or > 31)
                        continue;

                    var achId = bitKv["name"].AsString();
                    if (string.IsNullOrWhiteSpace(achId))
                        continue;

                    var displayNode = bitKv["display"];
                    var displayName = ResolveLocalizedText(displayNode["name"], language);
                    if (string.IsNullOrWhiteSpace(displayName))
                        displayName = achId;

                    var description = ResolveLocalizedText(displayNode["desc"], language);
                    var hiddenRaw = (displayNode["hidden"].AsString() ?? bitKv["hidden"].AsString() ?? "0").Trim();
                    var isHidden = hiddenRaw == "1" || string.Equals(hiddenRaw, "true", StringComparison.OrdinalIgnoreCase);

                    var icon = (displayNode["icon"].AsString() ?? string.Empty).Trim();
                    var iconGray = (displayNode["icon_gray"].AsString() ?? string.Empty).Trim();
                    if (string.IsNullOrEmpty(iconGray))
                        iconGray = icon;

                    var bitPermission = ParseKeyValueInt(bitKv["permission"], blockPermission);
                    var isProtected = (bitPermission & 2) != 0;

                    achievements.Add(new AchievementSchemaEntry
                    {
                        Id = achId,
                        StatId = statId,
                        BitIndex = bitIndex,
                        Name = displayName,
                        Description = description,
                        IconUnlocked = BuildAchievementIconUrl(appId, icon),
                        IconLocked = BuildAchievementIconUrl(appId, iconGray),
                        Hidden = isHidden,
                        ProtectedByServer = isProtected
                    });
                }
            }
            else if (
                rawType == "1" ||
                string.Equals(rawType, "INT", StringComparison.OrdinalIgnoreCase) ||
                rawType == "2" ||
                string.Equals(rawType, "FLOAT", StringComparison.OrdinalIgnoreCase) ||
                rawType == "3" ||
                string.Equals(rawType, "AVGRATE", StringComparison.OrdinalIgnoreCase))
            {
                var isFloat =
                    rawType == "2" ||
                    rawType == "3" ||
                    string.Equals(rawType, "FLOAT", StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(rawType, "AVGRATE", StringComparison.OrdinalIgnoreCase);

                var statApiId = statKv["name"].AsString();
                if (string.IsNullOrWhiteSpace(statApiId))
                    statApiId = $"stat_{statId}";

                var displayName = ResolveLocalizedText(statKv["display"]["name"], language);
                if (string.IsNullOrWhiteSpace(displayName))
                    displayName = statApiId;

                var incOnlyRaw = (statKv["incrementonly"].AsString() ?? "0").Trim();
                var incrementOnly = incOnlyRaw == "1" || string.Equals(incOnlyRaw, "true", StringComparison.OrdinalIgnoreCase);
                var isProtected = (blockPermission & 2) != 0;

                double defaultVal = 0;
                var defStr = statKv["default"].AsString();
                if (!string.IsNullOrWhiteSpace(defStr))
                {
                    _ = double.TryParse(defStr, NumberStyles.Float, CultureInfo.InvariantCulture, out defaultVal);
                }

                stats.Add(new StatSchemaEntry
                {
                    Id = statApiId,
                    StatNum = statId,
                    Name = displayName,
                    Kind = isFloat ? "float" : "int",
                    DefaultValue = defaultVal,
                    IncrementOnly = incrementOnly,
                    ProtectedByServer = isProtected
                });
            }
        }

        return new ParsedSamSchema
        {
            GameName = gameName,
            Achievements = achievements,
            Stats = stats
        };
    }

    public static (Dictionary<uint, uint> StatValues, Dictionary<(uint StatId, int BitIndex), long> UnlockTimes)
        TryReadLocalUserStatsBin(string filePath)
    {
        var statValues = new Dictionary<uint, uint>();
        var unlockTimes = new Dictionary<(uint, int), long>();

        if (!File.Exists(filePath))
            return (statValues, unlockTimes);

        try
        {
            using var fs = File.OpenRead(filePath);
            var kv = new KeyValue();
            if (!kv.TryReadAsBinary(fs))
                return (statValues, unlockTimes);

            var statsNode = kv["stats"];
            var children = statsNode != KeyValue.Invalid && statsNode.Children.Count > 0
                ? statsNode.Children
                : kv.Children;

            foreach (var entry in children)
            {
                if (!uint.TryParse(entry.Name, out var statId))
                    continue;

                var dataNode = entry["data"];
                if (dataNode != KeyValue.Invalid)
                {
                    var rawInt = dataNode.AsInteger(0);
                    statValues[statId] = unchecked((uint)rawInt);
                }

                var timesNode = entry["AchievementTimes"];
                if (timesNode != KeyValue.Invalid)
                {
                    foreach (var timeChild in timesNode.Children)
                    {
                        if (int.TryParse(timeChild.Name, out var bitIdx))
                        {
                            var ts = timeChild.AsLong(0);
                            if (ts > 0)
                                unlockTimes[(statId, bitIdx)] = ts;
                        }
                    }
                }
            }
        }
        catch
        {
            // Return partial or empty if file cannot be read
        }

        return (statValues, unlockTimes);
    }

    public async Task<GameSamData> ComposeSamDataAsync(
        int appId,
        string fallbackGameName,
        string source,
        ParsedSamSchema schema,
        IReadOnlyDictionary<uint, uint> rawStatValues,
        IReadOnlyDictionary<(uint StatId, int BitIndex), long> unlockTimes)
    {
        var globalPercents = await GetGlobalAchievementPercentagesAsync(appId);

        var achievements = new List<AchievementItem>(schema.Achievements.Count);
        foreach (var def in schema.Achievements)
        {
            var uStatId = unchecked((uint)def.StatId);
            var bitMask = 1u << def.BitIndex;
            var hasBit = rawStatValues.TryGetValue(uStatId, out var blockVal) && (blockVal & bitMask) != 0;
            var hasTime = unlockTimes.TryGetValue((uStatId, def.BitIndex), out var ts) && ts > 0;
            var isAchieved = hasBit || hasTime;

            double? globalPct = null;
            if (globalPercents.TryGetValue(def.Id, out var pct))
                globalPct = Math.Round(pct, 2);

            achievements.Add(new AchievementItem
            {
                Id = def.Id,
                BitIndex = def.BitIndex,
                StatId = def.StatId,
                Name = def.Name,
                Description = def.Description,
                IconUnlocked = def.IconUnlocked,
                IconLocked = def.IconLocked,
                Achieved = isAchieved,
                UnlockTimeUnix = isAchieved ? ts : 0,
                GlobalPercent = globalPct,
                Hidden = def.Hidden,
                ProtectedByServer = def.ProtectedByServer
            });
        }

        var stats = new List<StatItem>(schema.Stats.Count);
        foreach (var def in schema.Stats)
        {
            var uStatId = unchecked((uint)def.StatNum);
            double currentVal = def.DefaultValue;
            if (rawStatValues.TryGetValue(uStatId, out var rawBits))
            {
                currentVal = def.Kind == "float"
                    ? Math.Round(BitConverter.UInt32BitsToSingle(rawBits), 4)
                    : unchecked((int)rawBits);
            }

            stats.Add(new StatItem
            {
                Id = def.Id,
                StatNum = def.StatNum,
                Name = def.Name,
                Kind = def.Kind,
                Value = currentVal,
                IncrementOnly = def.IncrementOnly,
                ProtectedByServer = def.ProtectedByServer
            });
        }

        var resolvedName = !string.IsNullOrWhiteSpace(fallbackGameName)
            ? fallbackGameName
            : (!string.IsNullOrWhiteSpace(schema.GameName) ? schema.GameName : $"App {appId}");

        return new GameSamData
        {
            AppId = appId,
            GameName = resolvedName,
            Achievements = achievements,
            Stats = stats,
            Source = source
        };
    }

    public async Task<Dictionary<string, double>> GetGlobalAchievementPercentagesAsync(int appId)
    {
        if (_globalPercentCache.TryGetValue(appId, out var cached))
            return cached;

        var map = new Dictionary<string, double>(StringComparer.OrdinalIgnoreCase);
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(6));
            var url = $"https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={appId}";
            using var resp = await _httpClient.GetAsync(url, cts.Token);
            if (resp.IsSuccessStatusCode)
            {
                await using var stream = await resp.Content.ReadAsStreamAsync(cts.Token);
                using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: cts.Token);
                if (doc.RootElement.TryGetProperty("achievementpercentages", out var root) &&
                    root.TryGetProperty("achievements", out var arr) &&
                    arr.ValueKind == JsonValueKind.Array)
                {
                    foreach (var item in arr.EnumerateArray())
                    {
                        if (!item.TryGetProperty("name", out var nameEl) || nameEl.ValueKind != JsonValueKind.String)
                            continue;

                        var name = nameEl.GetString();
                        if (string.IsNullOrWhiteSpace(name))
                            continue;

                        if (item.TryGetProperty("percent", out var pctEl))
                        {
                            if (pctEl.ValueKind == JsonValueKind.Number && pctEl.TryGetDouble(out var d))
                            {
                                map[name] = d;
                            }
                            else if (pctEl.ValueKind == JsonValueKind.String &&
                                     double.TryParse(pctEl.GetString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var ds))
                            {
                                map[name] = ds;
                            }
                        }
                    }
                }
            }
        }
        catch
        {
            // Non-fatal if Steam Web API is unreachable
        }

        if (map.Count > 0)
            _globalPercentCache[appId] = map;

        return map;
    }

    private static string ResolveLocalizedText(KeyValue node, string language)
    {
        if (node == KeyValue.Invalid)
            return string.Empty;

        if (!string.IsNullOrWhiteSpace(node.Value))
            return node.Value.Trim();

        if (node.Children.Count == 0)
            return string.Empty;

        var preferVietnamese = string.Equals(language, "vi-VN", StringComparison.OrdinalIgnoreCase);
        string[] order = preferVietnamese
            ? ["vietnamese", "english", "tchinese", "schinese"]
            : ["english", "vietnamese"];

        foreach (var langKey in order)
        {
            var child = node[langKey];
            if (child != KeyValue.Invalid && !string.IsNullOrWhiteSpace(child.Value))
                return child.Value.Trim();
        }

        foreach (var child in node.Children)
        {
            if (!string.IsNullOrWhiteSpace(child.Value))
                return child.Value.Trim();
        }

        return string.Empty;
    }

    private static string BuildAchievementIconUrl(int appId, string iconFile)
    {
        if (string.IsNullOrWhiteSpace(iconFile))
            return string.Empty;

        if (iconFile.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
            iconFile.StartsWith("https://", StringComparison.OrdinalIgnoreCase))
            return iconFile;

        return $"https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/{appId}/{iconFile.TrimStart('/')}";
    }

    private static int ParseKeyValueInt(KeyValue kv, int fallback)
    {
        if (kv == KeyValue.Invalid)
            return fallback;

        var raw = kv.AsString();
        return int.TryParse(raw, NumberStyles.Integer, CultureInfo.InvariantCulture, out var val)
            ? val
            : fallback;
    }

    private static int ParseStringInt(string? raw, int fallback) =>
        int.TryParse(raw, NumberStyles.Integer, CultureInfo.InvariantCulture, out var val)
            ? val
            : fallback;
}
