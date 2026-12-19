// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room DTO contracts matching src/types/api.ts 100%

using System.Text.Json;
using System.Text.Json.Serialization;

namespace UziiiSteamManager.Models;

public static class AuthModes
{
    public const string SteamKit = "steamkit";
    public const string Local = "local";
}

public static class PersonaStates
{
    public const string Online = "Online";
    public const string Busy = "Busy";
    public const string Away = "Away";
    public const string Snooze = "Snooze";
    public const string LookingToTrade = "LookingToTrade";
    public const string LookingToPlay = "LookingToPlay";
    public const string Invisible = "Invisible";

    public static readonly HashSet<string> Valid = new(StringComparer.OrdinalIgnoreCase)
    {
        Online, Busy, Away, Snooze, LookingToTrade, LookingToPlay, Invisible
    };

    public static string Normalize(string? input)
    {
        if (string.IsNullOrWhiteSpace(input))
            return Online;

        foreach (var item in Valid)
        {
            if (string.Equals(item, input.Trim(), StringComparison.OrdinalIgnoreCase))
                return item;
        }

        return Online;
    }
}

public sealed class AccountProfile
{
    [JsonPropertyName("key")]
    public string Key { get; set; } = string.Empty;

    [JsonPropertyName("mode")]
    public string Mode { get; set; } = AuthModes.SteamKit;

    [JsonPropertyName("steamId")]
    public string SteamId { get; set; } = string.Empty;

    [JsonPropertyName("username")]
    public string Username { get; set; } = string.Empty;

    [JsonPropertyName("personaName")]
    public string PersonaName { get; set; } = string.Empty;

    [JsonPropertyName("avatarUrl")]
    public string? AvatarUrl { get; set; }

    [JsonPropertyName("personaState")]
    public string PersonaState { get; set; } = PersonaStates.Online;

    [JsonPropertyName("customStatus")]
    public string? CustomStatus { get; set; }
}

public sealed class LocalSteamAccountCandidate
{
    [JsonPropertyName("steamId")]
    public string SteamId { get; set; } = string.Empty;

    [JsonPropertyName("accountName")]
    public string AccountName { get; set; } = string.Empty;

    [JsonPropertyName("personaName")]
    public string PersonaName { get; set; } = string.Empty;

    [JsonPropertyName("avatarUrl")]
    public string? AvatarUrl { get; set; }

    [JsonPropertyName("mostRecent")]
    public bool MostRecent { get; set; }

    [JsonPropertyName("timestamp")]
    public long Timestamp { get; set; }
}

public sealed class QrSessionStartResponse
{
    [JsonPropertyName("sessionId")]
    public string SessionId { get; set; } = string.Empty;

    [JsonPropertyName("challengeUrl")]
    public string ChallengeUrl { get; set; } = string.Empty;
}

public sealed class QrSessionStatusDto
{
    [JsonPropertyName("state")]
    public string State { get; set; } = "waiting";

    [JsonPropertyName("challengeUrl")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? ChallengeUrl { get; set; }

    [JsonPropertyName("account")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public AccountProfile? Account { get; set; }

    [JsonPropertyName("message")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? Message { get; set; }

    public static QrSessionStatusDto Waiting(string challengeUrl) => new()
    {
        State = "waiting",
        ChallengeUrl = challengeUrl
    };

    public static QrSessionStatusDto Scanned(string challengeUrl) => new()
    {
        State = "scanned",
        ChallengeUrl = challengeUrl
    };

    public static QrSessionStatusDto Approved(AccountProfile account) => new()
    {
        State = "approved",
        Account = account
    };

    public static QrSessionStatusDto Expired(string message) => new()
    {
        State = "expired",
        Message = message
    };

    public static QrSessionStatusDto Error(string message) => new()
    {
        State = "error",
        Message = message
    };
}

public sealed record AuthenticatedLoginResponse(
    [property: JsonPropertyName("status")] string Status,
    [property: JsonPropertyName("account")] AccountProfile Account)
{
    public static AuthenticatedLoginResponse From(AccountProfile account) =>
        new("authenticated", account);
}

public sealed record GuardRequiredLoginResponse(
    [property: JsonPropertyName("status")] string Status,
    [property: JsonPropertyName("pendingId")] string PendingId,
    [property: JsonPropertyName("guardKind")] string GuardKind,
    [property: JsonPropertyName("hint")] string? Hint)
{
    public static GuardRequiredLoginResponse Create(string pendingId, string guardKind, string? hint) =>
        new("guard_required", pendingId, guardKind, hint);
}

public sealed record ErrorLoginResponse(
    [property: JsonPropertyName("status")] string Status,
    [property: JsonPropertyName("message")] string Message)
{
    public static ErrorLoginResponse Create(string message) =>
        new("error", message);
}

public sealed class GameItem
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;

    [JsonPropertyName("playtimeMinutes")]
    public int PlaytimeMinutes { get; set; }

    [JsonPropertyName("lastPlayedUnix")]
    public long LastPlayedUnix { get; set; }

    [JsonPropertyName("achievementsUnlocked")]
    public int? AchievementsUnlocked { get; set; }

    [JsonPropertyName("achievementsTotal")]
    public int? AchievementsTotal { get; set; }

    [JsonPropertyName("cardDropsRemaining")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public int? CardDropsRemaining { get; set; }

    [JsonPropertyName("coverUrl")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? CoverUrl { get; set; }

    [JsonPropertyName("headerUrl")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? HeaderUrl { get; set; }

    [JsonPropertyName("heroUrl")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? HeroUrl { get; set; }
}

public sealed class AchievementItem
{
    [JsonPropertyName("id")]
    public string Id { get; set; } = string.Empty;

    [JsonPropertyName("bitIndex")]
    public int BitIndex { get; set; }

    [JsonPropertyName("statId")]
    public int StatId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;

    [JsonPropertyName("description")]
    public string Description { get; set; } = string.Empty;

    [JsonPropertyName("iconUnlocked")]
    public string IconUnlocked { get; set; } = string.Empty;

    [JsonPropertyName("iconLocked")]
    public string IconLocked { get; set; } = string.Empty;

    [JsonPropertyName("achieved")]
    public bool Achieved { get; set; }

    [JsonPropertyName("unlockTimeUnix")]
    public long UnlockTimeUnix { get; set; }

    [JsonPropertyName("globalPercent")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public double? GlobalPercent { get; set; }

    [JsonPropertyName("hidden")]
    public bool Hidden { get; set; }

    [JsonPropertyName("protectedByServer")]
    public bool ProtectedByServer { get; set; }
}

public sealed class StatItem
{
    [JsonPropertyName("id")]
    public string Id { get; set; } = string.Empty;

    [JsonPropertyName("statNum")]
    public int StatNum { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;

    [JsonPropertyName("kind")]
    public string Kind { get; set; } = "int";

    [JsonPropertyName("value")]
    public double Value { get; set; }

    [JsonPropertyName("incrementOnly")]
    public bool IncrementOnly { get; set; }

    [JsonPropertyName("protectedByServer")]
    public bool ProtectedByServer { get; set; }
}

public sealed class GameSamData
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("gameName")]
    public string GameName { get; set; } = string.Empty;

    [JsonPropertyName("achievements")]
    public List<AchievementItem> Achievements { get; set; } = [];

    [JsonPropertyName("stats")]
    public List<StatItem> Stats { get; set; } = [];

    [JsonPropertyName("source")]
    public string Source { get; set; } = "steamkit_cm";
}

public sealed class IdlingStatus
{
    [JsonPropertyName("activeAppIds")]
    public List<int> ActiveAppIds { get; set; } = [];

    [JsonPropertyName("currentBatchAppIds")]
    public List<int> CurrentBatchAppIds { get; set; } = [];

    [JsonPropertyName("batchIndex")]
    public int BatchIndex { get; set; } = 1;

    [JsonPropertyName("batchCount")]
    public int BatchCount { get; set; } = 1;

    [JsonPropertyName("nextRotationAtUnixMs")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public long? NextRotationAtUnixMs { get; set; }

    [JsonPropertyName("isCmConnected")]
    public bool IsCmConnected { get; set; }

    [JsonPropertyName("startedAtUnixMs")]
    public Dictionary<int, long> StartedAtUnixMs { get; set; } = [];

    [JsonPropertyName("autoIdleAppIds")]
    public List<int> AutoIdleAppIds { get; set; } = [];

    [JsonPropertyName("autoIdleEnabled")]
    public bool AutoIdleEnabled { get; set; }
}

public sealed class QueuedGameRef
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;
}

public sealed class RecentUnlockItem
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("gameName")]
    public string GameName { get; set; } = string.Empty;

    [JsonPropertyName("achievementId")]
    public string AchievementId { get; set; } = string.Empty;

    [JsonPropertyName("achievementName")]
    public string AchievementName { get; set; } = string.Empty;

    [JsonPropertyName("iconUrl")]
    public string IconUrl { get; set; } = string.Empty;

    [JsonPropertyName("unlockedAtMs")]
    public long UnlockedAtMs { get; set; }
}

public sealed class TimedUnlockerState
{
    [JsonPropertyName("isRunning")]
    public bool IsRunning { get; set; }

    [JsonPropertyName("startedAtMs")]
    public long StartedAtMs { get; set; }

    [JsonPropertyName("intervalMinSec")]
    public int IntervalMinSec { get; set; } = 30;

    [JsonPropertyName("intervalMaxSec")]
    public int IntervalMaxSec { get; set; } = 90;

    [JsonPropertyName("idleWhileUnlocking")]
    public bool IdleWhileUnlocking { get; set; } = true;

    [JsonPropertyName("skipHidden")]
    public bool SkipHidden { get; set; }

    [JsonPropertyName("queue")]
    public List<QueuedGameRef> Queue { get; set; } = [];

    [JsonPropertyName("currentAppId")]
    public int? CurrentAppId { get; set; }

    [JsonPropertyName("currentAppName")]
    public string? CurrentAppName { get; set; }

    [JsonPropertyName("nextAchievementName")]
    public string? NextAchievementName { get; set; }

    [JsonPropertyName("nextUnlockAtMs")]
    public long? NextUnlockAtMs { get; set; }

    [JsonPropertyName("unlockedThisSession")]
    public int UnlockedThisSession { get; set; }

    [JsonPropertyName("remainingCount")]
    public int RemainingCount { get; set; }

    [JsonPropertyName("recentUnlocks")]
    public List<RecentUnlockItem> RecentUnlocks { get; set; } = [];
}

public sealed class FarmerActiveGame
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;

    [JsonPropertyName("dropsRemaining")]
    public int DropsRemaining { get; set; }

    [JsonPropertyName("initialDrops")]
    public int InitialDrops { get; set; }

    [JsonPropertyName("playtimeHours")]
    public double PlaytimeHours { get; set; }
}

public sealed class FarmerQueuedGame
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;

    [JsonPropertyName("dropsRemaining")]
    public int DropsRemaining { get; set; }

    [JsonPropertyName("playtimeHours")]
    public double PlaytimeHours { get; set; }
}

public sealed class CardFarmerState
{
    [JsonPropertyName("isRunning")]
    public bool IsRunning { get; set; }

    [JsonPropertyName("startedAtMs")]
    public long StartedAtMs { get; set; }

    [JsonPropertyName("hasCommunityCookies")]
    public bool HasCommunityCookies { get; set; }

    [JsonPropertyName("activeGames")]
    public List<FarmerActiveGame> ActiveGames { get; set; } = [];

    [JsonPropertyName("queuedGames")]
    public List<FarmerQueuedGame> QueuedGames { get; set; } = [];

    [JsonPropertyName("completedGames")]
    public List<QueuedGameRef> CompletedGames { get; set; } = [];

    [JsonPropertyName("cardsDroppedThisSession")]
    public int CardsDroppedThisSession { get; set; }

    [JsonPropertyName("nextCheckAtMs")]
    public long? NextCheckAtMs { get; set; }
}

public sealed class FreeSteamDealItem
{
    [JsonPropertyName("appId")]
    public int AppId { get; set; }

    [JsonPropertyName("packageId")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public int? PackageId { get; set; }

    [JsonPropertyName("parentAppId")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public int? ParentAppId { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = string.Empty;

    [JsonPropertyName("kind")]
    public string Kind { get; set; } = "giveaway";

    [JsonPropertyName("itemTypeLabel")]
    public string ItemTypeLabel { get; set; } = "Game";

    [JsonPropertyName("shortDescription")]
    public string ShortDescription { get; set; } = string.Empty;

    [JsonPropertyName("publisher")]
    public string Publisher { get; set; } = string.Empty;

    [JsonPropertyName("originalPriceFormatted")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? OriginalPriceFormatted { get; set; }

    [JsonPropertyName("finalPriceFormatted")]
    public string FinalPriceFormatted { get; set; } = "0₫";

    [JsonPropertyName("discountPct")]
    public int DiscountPct { get; set; }

    [JsonPropertyName("freeToKeepEndsUnix")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public long? FreeToKeepEndsUnix { get; set; }

    [JsonPropertyName("headerUrl")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? HeaderUrl { get; set; }

    [JsonPropertyName("coverUrl")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? CoverUrl { get; set; }

    [JsonPropertyName("storeUrl")]
    public string StoreUrl { get; set; } = string.Empty;
}

public sealed class FreeSteamEventsCatalog
{
    [JsonPropertyName("fetchedAtUnixMs")]
    public long FetchedAtUnixMs { get; set; }

    [JsonPropertyName("giveaways")]
    public List<FreeSteamDealItem> Giveaways { get; set; } = [];

    [JsonPropertyName("trendingFree")]
    public List<FreeSteamDealItem> TrendingFree { get; set; } = [];
}

public sealed class DiscordRpcStatus
{
    [JsonPropertyName("enabled")]
    public bool Enabled { get; set; }

    [JsonPropertyName("connected")]
    public bool Connected { get; set; }

    [JsonPropertyName("activeGameAppId")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public int? ActiveGameAppId { get; set; }

    [JsonPropertyName("activeGameName")]
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public string? ActiveGameName { get; set; }

    [JsonPropertyName("statusMessage")]
    public string StatusMessage { get; set; } = string.Empty;
}

public sealed class AppPreferences
{
    [JsonPropertyName("language")]
    public string Language { get; set; } = "vi-VN";

    [JsonPropertyName("theme")]
    public string Theme { get; set; } = "default";

    [JsonPropertyName("font")]
    public string Font { get; set; } = "beVietnamPro";

    [JsonPropertyName("cardStyle")]
    public string CardStyle { get; set; } = "cover";

    [JsonPropertyName("customBackgroundDataUrl")]
    public string? CustomBackgroundDataUrl { get; set; }

    [JsonPropertyName("disableTooltips")]
    public bool DisableTooltips { get; set; }

    [JsonPropertyName("closeToTray")]
    public bool CloseToTray { get; set; } = true;

    [JsonPropertyName("startMinimized")]
    public bool StartMinimized { get; set; }

    [JsonPropertyName("antiAway")]
    public bool AntiAway { get; set; } = true;

    [JsonPropertyName("steamWebApiKey")]
    public string? SteamWebApiKey { get; set; }

    [JsonPropertyName("steamSessionIdCookie")]
    public string? SteamSessionIdCookie { get; set; }

    [JsonPropertyName("steamLoginSecureCookie")]
    public string? SteamLoginSecureCookie { get; set; }

    [JsonPropertyName("discordRpcEnabled")]
    public bool DiscordRpcEnabled { get; set; }

    [JsonPropertyName("discordRpcMode")]
    public string DiscordRpcMode { get; set; } = "auto";

    [JsonPropertyName("discordRpcCustomAppId")]
    public int? DiscordRpcCustomAppId { get; set; }

    [JsonPropertyName("discordRpcCustomState")]
    public string? DiscordRpcCustomState { get; set; } = "Đang chơi trên Steam";

    [JsonPropertyName("discordRpcClientId")]
    public string? DiscordRpcClientId { get; set; }

    [JsonPropertyName("discordRpcShowButton")]
    public bool DiscordRpcShowButton { get; set; } = true;

    [JsonPropertyName("ambientForceMotion")]
    public bool AmbientForceMotion { get; set; } = true;

    [JsonPropertyName("ambientIntensity")]
    public double AmbientIntensity { get; set; } = 0.9;

    [JsonPropertyName("ambientFps")]
    public int AmbientFps { get; set; } = 30;

    [JsonPropertyName("ambientInteractive")]
    public bool AmbientInteractive { get; set; } = true;

    public AppPreferences Clone() => new()
    {
        Language = Language,
        Theme = Theme,
        Font = Font,
        CardStyle = CardStyle,
        CustomBackgroundDataUrl = CustomBackgroundDataUrl,
        DisableTooltips = DisableTooltips,
        CloseToTray = CloseToTray,
        StartMinimized = StartMinimized,
        AntiAway = AntiAway,
        SteamWebApiKey = SteamWebApiKey,
        SteamSessionIdCookie = SteamSessionIdCookie,
        SteamLoginSecureCookie = SteamLoginSecureCookie,
        DiscordRpcEnabled = DiscordRpcEnabled,
        DiscordRpcMode = DiscordRpcMode,
        DiscordRpcCustomAppId = DiscordRpcCustomAppId,
        DiscordRpcCustomState = DiscordRpcCustomState,
        DiscordRpcClientId = DiscordRpcClientId,
        DiscordRpcShowButton = DiscordRpcShowButton,
        AmbientForceMotion = AmbientForceMotion,
        AmbientIntensity = AmbientIntensity,
        AmbientFps = AmbientFps,
        AmbientInteractive = AmbientInteractive
    };

    public void ApplyJsonPatch(JsonElement patch)
    {
        if (patch.ValueKind != JsonValueKind.Object)
            return;

        if (patch.TryGetProperty("language", out var lang) && lang.ValueKind == JsonValueKind.String)
        {
            var val = lang.GetString();
            if (val is "vi-VN" or "en-US")
                Language = val;
        }

        if (patch.TryGetProperty("theme", out var theme) && theme.ValueKind == JsonValueKind.String)
            Theme = theme.GetString() ?? "default";

        if (patch.TryGetProperty("font", out var font) && font.ValueKind == JsonValueKind.String)
            Font = font.GetString() ?? "beVietnamPro";

        if (patch.TryGetProperty("cardStyle", out var cs) && cs.ValueKind == JsonValueKind.String)
        {
            var val = cs.GetString();
            if (val is "cover" or "banner")
                CardStyle = val;
        }

        if (patch.TryGetProperty("customBackgroundDataUrl", out var bg))
            CustomBackgroundDataUrl = bg.ValueKind == JsonValueKind.String ? bg.GetString() : null;

        if (patch.TryGetProperty("disableTooltips", out var dt) && dt.ValueKind is JsonValueKind.True or JsonValueKind.False)
            DisableTooltips = dt.GetBoolean();

        if (patch.TryGetProperty("closeToTray", out var ctt) && ctt.ValueKind is JsonValueKind.True or JsonValueKind.False)
            CloseToTray = ctt.GetBoolean();

        if (patch.TryGetProperty("startMinimized", out var sm) && sm.ValueKind is JsonValueKind.True or JsonValueKind.False)
            StartMinimized = sm.GetBoolean();

        if (patch.TryGetProperty("antiAway", out var aa) && aa.ValueKind is JsonValueKind.True or JsonValueKind.False)
            AntiAway = aa.GetBoolean();

        if (patch.TryGetProperty("steamWebApiKey", out var apiKey))
            SteamWebApiKey = apiKey.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(apiKey.GetString())
                ? apiKey.GetString()!.Trim()
                : null;

        if (patch.TryGetProperty("steamSessionIdCookie", out var sid))
            SteamSessionIdCookie = sid.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(sid.GetString())
                ? sid.GetString()!.Trim()
                : null;

        if (patch.TryGetProperty("steamLoginSecureCookie", out var sls))
            SteamLoginSecureCookie = sls.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(sls.GetString())
                ? sls.GetString()!.Trim()
                : null;

        if (patch.TryGetProperty("discordRpcEnabled", out var dre) && dre.ValueKind is JsonValueKind.True or JsonValueKind.False)
            DiscordRpcEnabled = dre.GetBoolean();

        if (patch.TryGetProperty("discordRpcMode", out var drm) && drm.ValueKind == JsonValueKind.String)
        {
            var m = drm.GetString();
            if (m is "auto" or "custom")
                DiscordRpcMode = m;
        }

        if (patch.TryGetProperty("discordRpcCustomAppId", out var drca))
        {
            DiscordRpcCustomAppId = drca.ValueKind == JsonValueKind.Number && drca.TryGetInt32(out var aid) && aid > 0
                ? aid
                : null;
        }

        if (patch.TryGetProperty("discordRpcCustomState", out var drcs))
        {
            DiscordRpcCustomState = drcs.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(drcs.GetString())
                ? drcs.GetString()!.Trim()
                : null;
        }

        if (patch.TryGetProperty("discordRpcClientId", out var drci))
        {
            DiscordRpcClientId = drci.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(drci.GetString())
                ? drci.GetString()!.Trim()
                : null;
        }

        if (patch.TryGetProperty("discordRpcShowButton", out var drsb) && drsb.ValueKind is JsonValueKind.True or JsonValueKind.False)
            DiscordRpcShowButton = drsb.GetBoolean();

        if (patch.TryGetProperty("ambientForceMotion", out var afm) && afm.ValueKind is JsonValueKind.True or JsonValueKind.False)
            AmbientForceMotion = afm.GetBoolean();

        if (patch.TryGetProperty("ambientIntensity", out var ai) &&
            ai.ValueKind == JsonValueKind.Number &&
            ai.TryGetDouble(out var aiVal) &&
            double.IsFinite(aiVal))
        {
            AmbientIntensity = Math.Clamp(aiVal, 0.15, 1.5);
        }

        if (patch.TryGetProperty("ambientFps", out var afps) && afps.ValueKind == JsonValueKind.Number)
        {
            if (afps.TryGetInt32(out var fpsInt))
                AmbientFps = Math.Clamp(fpsInt, 12, 60);
            else if (afps.TryGetDouble(out var fpsDbl) && double.IsFinite(fpsDbl))
                AmbientFps = Math.Clamp((int)Math.Round(fpsDbl), 12, 60);
        }

        if (patch.TryGetProperty("ambientInteractive", out var aint) && aint.ValueKind is JsonValueKind.True or JsonValueKind.False)
            AmbientInteractive = aint.GetBoolean();
    }
}

public sealed class EngineBootstrapState
{
    [JsonPropertyName("engineVersion")]
    public string EngineVersion { get; set; } = "Open Beta Version";

    [JsonPropertyName("isDesktopWebView")]
    public bool IsDesktopWebView { get; set; }

    [JsonPropertyName("isSteamInstalled")]
    public bool IsSteamInstalled { get; set; }

    [JsonPropertyName("isSteamRunning")]
    public bool IsSteamRunning { get; set; }

    [JsonPropertyName("activeAccount")]
    public AccountProfile? ActiveAccount { get; set; }

    [JsonPropertyName("savedAccounts")]
    public List<AccountProfile> SavedAccounts { get; set; } = [];

    [JsonPropertyName("preferences")]
    public AppPreferences Preferences { get; set; } = new();

    [JsonPropertyName("idling")]
    public IdlingStatus Idling { get; set; } = new();

    [JsonPropertyName("favorites")]
    public List<int> Favorites { get; set; } = [];

    [JsonPropertyName("timedUnlocker")]
    public TimedUnlockerState TimedUnlocker { get; set; } = new();

    [JsonPropertyName("cardFarmer")]
    public CardFarmerState CardFarmer { get; set; } = new();

    [JsonPropertyName("discordRpc")]
    public DiscordRpcStatus DiscordRpc { get; set; } = new();

    [JsonPropertyName("freeGiveawayCount")]
    public int FreeGiveawayCount { get; set; }
}

public sealed record FreeClaimRequest(
    [property: JsonPropertyName("appId")] int AppId,
    [property: JsonPropertyName("parentAppId")] int? ParentAppId);

// Request payload models
public sealed record LocalSelectRequest(
    [property: JsonPropertyName("steamId")] string SteamId);

public sealed record CredentialsLoginRequest(
    [property: JsonPropertyName("username")] string Username,
    [property: JsonPropertyName("password")] string Password);

public sealed record GuardCodeRequest(
    [property: JsonPropertyName("pendingId")] string PendingId,
    [property: JsonPropertyName("code")] string? Code);

public sealed record AccountKeyRequest(
    [property: JsonPropertyName("key")] string Key);

public sealed record PresenceUpdateRequest(
    [property: JsonPropertyName("personaState")] string PersonaState,
    [property: JsonPropertyName("customStatus")] string? CustomStatus);

public sealed record AppIdRequest(
    [property: JsonPropertyName("appId")] int AppId);

public sealed record AppIdListRequest(
    [property: JsonPropertyName("appIds")] List<int>? AppIds);

public sealed record AutoIdleListRequest(
    [property: JsonPropertyName("appIds")] List<int>? AppIds,
    [property: JsonPropertyName("enabled")] bool Enabled);

public sealed record SamAchievementsUpdateRequest(
    [property: JsonPropertyName("unlockIds")] List<string>? UnlockIds,
    [property: JsonPropertyName("lockIds")] List<string>? LockIds);

public sealed record SamStatMutation(
    [property: JsonPropertyName("id")] string Id,
    [property: JsonPropertyName("value")] double Value);

public sealed record SamStatsUpdateRequest(
    [property: JsonPropertyName("updates")] List<SamStatMutation>? Updates);

public sealed record TimedUnlockerConfigRequest(
    [property: JsonPropertyName("queue")] List<QueuedGameRef>? Queue,
    [property: JsonPropertyName("intervalMinSec")] int IntervalMinSec,
    [property: JsonPropertyName("intervalMaxSec")] int IntervalMaxSec,
    [property: JsonPropertyName("idleWhileUnlocking")] bool IdleWhileUnlocking,
    [property: JsonPropertyName("skipHidden")] bool SkipHidden);

public sealed record WindowStateResponse(
    [property: JsonPropertyName("isDesktop")] bool IsDesktop,
    [property: JsonPropertyName("isMaximized")] bool IsMaximized);

public sealed record WindowMaximizeResponse(
    [property: JsonPropertyName("isMaximized")] bool IsMaximized);
