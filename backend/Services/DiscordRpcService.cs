// Copyright (c) 2026 @uziii2208 — MIT License
// Native Windows Named-Pipe Discord Rich Presence Service (discord-ipc-0..9)
// Automatically resolves each Steam game's official Discord Detectable Application ID (25,700+ games via third_party_skus Steam AppID mapping,
// e.g. Forza Horizon 6 #2483190 -> 1445163122284429375, with verified official "Steam" 1441992353979170936 fallback)
// so Discord displays "Playing <Exact Game Title>" in bold with zero user configuration!

using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.Win32.SafeHandles;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class DiscordDetectableCacheDocument
{
    [JsonPropertyName("fetchedAtUnixSec")]
    public long FetchedAtUnixSec { get; set; }

    [JsonPropertyName("bySteamAppId")]
    public Dictionary<int, string> BySteamAppId { get; set; } = [];

    [JsonPropertyName("byNormTitle")]
    [JsonObjectCreationHandling(JsonObjectCreationHandling.Populate)]
    public Dictionary<string, string> ByNormTitle { get; set; } = new(StringComparer.OrdinalIgnoreCase);
}

public sealed class DiscordRpcService : IDisposable
{
    // Verified official "Steam" Application ID on Discord's /api/v9/oauth2/applications/{id}/rpc (HTTP 200 OK)
    private const string OfficialSteamDiscordAppId = "1441992353979170936";
    private const string DetectableApiUrl = "https://discord.com/api/v9/applications/detectable";
    private static readonly TimeSpan DetectableCacheTtl = TimeSpan.FromDays(5);
    private static readonly double[] DiscordClosedBackoffSeconds = [3.5, 8.0, 15.0, 30.0];

    private const int OpcodeHandshake = 0;
    private const int OpcodeFrame = 1;
    private const int OpcodeClose = 2;
    private const int OpcodePing = 3;
    private const int OpcodePong = 4;

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool PeekNamedPipe(
        SafePipeHandle hNamedPipe,
        IntPtr lpBuffer,
        uint nBufferSize,
        IntPtr lpBytesRead,
        out uint lpTotalBytesAvail,
        IntPtr lpBytesLeftThisMessage);

    private static readonly JsonSerializerOptions JsonOpts = new(JsonSerializerDefaults.Web);

    private readonly HttpClient _httpClient;
    private readonly StorageService _storage;
    private readonly SteamKitEngine _steamEngine;
    private readonly ArtworkResolverService _artwork;
    private readonly string _detectableCachePath;

    private readonly object _stateLock = new();
    private readonly object _diskCacheLock = new();
    private readonly SemaphoreSlim _catalogGate = new(1, 1);
    private readonly CancellationTokenSource _loopCts = new();
    private readonly SemaphoreSlim _wakeSignal = new(0, 1);

    private Dictionary<int, string> _discordIdBySteamApp = [];
    private Dictionary<string, string> _discordIdByTitle = new(StringComparer.OrdinalIgnoreCase);
    private long _catalogLoadedAtSec;
    private bool _diskCacheLoaded;

    private NamedPipeClientStream? _pipe;
    private string? _connectedClientId;
    private string? _lastPayloadSignature;
    private DateTimeOffset _lastActivitySentAt = DateTimeOffset.MinValue;
    private long _fallbackStartUnixMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

    private DiscordRpcStatus _status = new()
    {
        Enabled = false,
        Connected = false,
        StatusMessage = "Đang tắt"
    };

    public DiscordRpcService(
        HttpClient httpClient,
        StorageService storage,
        SteamKitEngine steamEngine,
        ArtworkResolverService artwork)
    {
        _httpClient = httpClient;
        _storage = storage;
        _steamEngine = steamEngine;
        _artwork = artwork;
        _detectableCachePath = Path.Combine(storage.RootDirectory, "cache", "discord_detectable_v1.json");

        if (_storage.GetPreferences().DiscordRpcEnabled)
        {
            EnsureDetectableDiskCacheLoaded();
        }

        _ = Task.Run(RunReconcileLoopAsync);
    }

    public DiscordRpcStatus GetStatus()
    {
        lock (_stateLock)
        {
            return new DiscordRpcStatus
            {
                Enabled = _status.Enabled,
                Connected = _status.Connected,
                ActiveGameAppId = _status.ActiveGameAppId,
                ActiveGameName = _status.ActiveGameName,
                StatusMessage = _status.StatusMessage
            };
        }
    }

    public void TriggerSync()
    {
        if (_wakeSignal.CurrentCount == 0)
        {
            try
            {
                _wakeSignal.Release();
            }
            catch
            {
                // Already signaled
            }
        }
    }

    private enum ReconcileOutcome
    {
        DisabledAndDisconnected,
        DiscordDesktopClosed,
        ActiveOrWaiting
    }

    private async Task RunReconcileLoopAsync()
    {
        var closedBackoffStep = 0;

        while (!_loopCts.Token.IsCancellationRequested)
        {
            ReconcileOutcome outcome;
            try
            {
                outcome = await ReconcileOnceAsync(_loopCts.Token);
            }
            catch
            {
                DisconnectPipe();
                outcome = ReconcileOutcome.DiscordDesktopClosed;
            }

            TimeSpan nextWait;
            switch (outcome)
            {
                case ReconcileOutcome.DisabledAndDisconnected:
                    closedBackoffStep = 0;
                    nextWait = TimeSpan.FromSeconds(60);
                    break;

                case ReconcileOutcome.DiscordDesktopClosed:
                    var idx = Math.Min(closedBackoffStep, DiscordClosedBackoffSeconds.Length - 1);
                    nextWait = TimeSpan.FromSeconds(DiscordClosedBackoffSeconds[idx]);
                    if (closedBackoffStep < DiscordClosedBackoffSeconds.Length - 1)
                        closedBackoffStep++;
                    break;

                default:
                    closedBackoffStep = 0;
                    nextWait = TimeSpan.FromSeconds(3.5);
                    break;
            }

            try
            {
                await _wakeSignal.WaitAsync(nextWait, _loopCts.Token);
            }
            catch (OperationCanceledException)
            {
                break;
            }
        }

        ClearAndClosePipe();
    }

    private async Task<ReconcileOutcome> ReconcileOnceAsync(CancellationToken ct)
    {
        var prefs = _storage.GetPreferences();
        if (!prefs.DiscordRpcEnabled)
        {
            if (_pipe is not null)
            {
                ClearAndClosePipe();
            }

            UpdateStatus(false, false, null, null, prefs.Language == "en-US" ? "Disabled" : "Đang tắt");
            return ReconcileOutcome.DisabledAndDisconnected;
        }

        EnsureDetectableDiskCacheLoaded();

        // Determine which specific Steam game to showcase on Discord
        var idling = _steamEngine.GetIdlingStatus();
        int? targetAppId = null;

        if (string.Equals(prefs.DiscordRpcMode, "custom", StringComparison.OrdinalIgnoreCase) &&
            prefs.DiscordRpcCustomAppId is > 0)
        {
            targetAppId = prefs.DiscordRpcCustomAppId.Value;
        }
        else if (idling.CurrentBatchAppIds.Count > 0)
        {
            targetAppId = idling.CurrentBatchAppIds[0];
        }
        else if (idling.ActiveAppIds.Count > 0)
        {
            targetAppId = idling.ActiveAppIds[0];
        }

        if (targetAppId is null or <= 0)
        {
            if (_pipe is { IsConnected: true } && _lastPayloadSignature != "IDLE_NONE")
            {
                await TrySendClearActivityAsync(ct);
                _lastPayloadSignature = "IDLE_NONE";
            }

            UpdateStatus(
                true,
                _pipe?.IsConnected == true,
                null,
                null,
                prefs.Language == "en-US"
                    ? "Waiting for an idling game or pin a specific game"
                    : "Đang chờ treo game (hoặc bấm icon Discord trên thẻ game bất kỳ)");
            return ReconcileOutcome.ActiveOrWaiting;
        }

        var appId = targetAppId.Value;
        var gameName = _steamEngine.GetKnownGameName(appId);

        // Ensure official Discord detectable catalog is loaded so we match the game's real Discord Application ID!
        await EnsureDetectableCatalogLoadedAsync(ct);

        var (resolvedClientId, isExactGameClientId) = ResolveDiscordClientId(
            appId,
            gameName,
            prefs.DiscordRpcClientId);

        var art = _artwork.TryGetCached(appId);
        var imageUrl = SanitizeDiscordImageUrl(art?.CoverUrl ?? art?.HeaderUrl, appId);

        var startMs = idling.StartedAtUnixMs.TryGetValue(appId, out var idleTs) && idleTs > 0
            ? idleTs
            : _fallbackStartUnixMs;

        // Reconnect pipe if disconnected or if switching to a different game's official Discord Application ID!
        if (_pipe is null || !_pipe.IsConnected || _connectedClientId != resolvedClientId)
        {
            ClearAndClosePipe();
            var (ok, errMsg) = await TryConnectAndHandshakeAsync(resolvedClientId, prefs.Language, ct);
            if (!ok && !string.IsNullOrWhiteSpace(prefs.DiscordRpcClientId) && resolvedClientId != OfficialSteamDiscordAppId)
            {
                // If user entered a bad custom Client ID, fall back automatically to the game's official ID!
                var (autoId, autoExact) = ResolveDiscordClientId(appId, gameName, customClientId: null);
                resolvedClientId = autoId;
                isExactGameClientId = autoExact;
                (ok, errMsg) = await TryConnectAndHandshakeAsync(resolvedClientId, prefs.Language, ct);
            }

            if (!ok)
            {
                UpdateStatus(true, false, appId, gameName, errMsg);
                return ReconcileOutcome.DiscordDesktopClosed;
            }
        }

        var stateText = string.IsNullOrWhiteSpace(prefs.DiscordRpcCustomState)
            ? (prefs.Language == "en-US" ? "Playing on Steam" : "Đang chơi trên Steam")
            : prefs.DiscordRpcCustomState.Trim();

        // When using the game's own official Discord App ID, the bold header already says "Playing Forza Horizon 6",
        // so details can show a rich subtitle or custom state cleanly without redundant duplication!
        var detailsText = isExactGameClientId
            ? stateText
            : gameName;
        var secondaryStateText = isExactGameClientId
            ? $"Steam • AppID {appId}"
            : stateText;

        var signature = $"{resolvedClientId}|{appId}|{detailsText}|{secondaryStateText}|{imageUrl}|{startMs}|{prefs.DiscordRpcShowButton}";
        var needsPeriodicRefresh = DateTimeOffset.UtcNow - _lastActivitySentAt > TimeSpan.FromSeconds(25);
        if (signature != _lastPayloadSignature || needsPeriodicRefresh)
        {
            _fallbackStartUnixMs = startMs;
            var sent = await SendActivityWithMultiTierFallbackAsync(
                appId,
                gameName,
                detailsText,
                secondaryStateText,
                imageUrl,
                startMs,
                prefs.DiscordRpcShowButton,
                prefs.Language,
                ct);

            if (!sent)
            {
                DisconnectPipe();
                UpdateStatus(
                    true,
                    false,
                    appId,
                    gameName,
                    prefs.Language == "en-US" ? "Reconnecting to Discord Desktop..." : "Đang kết nối lại Discord Desktop...");
                return ReconcileOutcome.DiscordDesktopClosed;
            }

            _lastPayloadSignature = signature;
            _lastActivitySentAt = DateTimeOffset.UtcNow;
        }
        else
        {
            // Zero-blocking Win32 PeekNamedPipe check for Discord PING or pipe closure
            await PumpPendingPingFramesAsync(ct);
            if (_pipe is null || !_pipe.IsConnected)
            {
                return ReconcileOutcome.DiscordDesktopClosed;
            }
        }

        UpdateStatus(
            true,
            true,
            appId,
            gameName,
            prefs.Language == "en-US"
                ? $"Showing \"{gameName}\" on Discord"
                : $"Đang hiển thị \"{gameName}\" trên Discord");
        return ReconcileOutcome.ActiveOrWaiting;
    }

    private (string ClientId, bool IsExactGameMatch) ResolveDiscordClientId(
        int steamAppId,
        string gameName,
        string? customClientId)
    {
        if (!string.IsNullOrWhiteSpace(customClientId))
        {
            var trimmed = customClientId.Trim();
            if (trimmed.All(char.IsAsciiDigit) && trimmed.Length >= 17)
                return (trimmed, true);
        }

        if (_discordIdBySteamApp.TryGetValue(steamAppId, out var byAppId) && !string.IsNullOrWhiteSpace(byAppId))
        {
            return (byAppId, true);
        }

        var norm = NormalizeTitle(gameName);
        if (!string.IsNullOrEmpty(norm) && _discordIdByTitle.TryGetValue(norm, out var byTitle) && !string.IsNullOrWhiteSpace(byTitle))
        {
            return (byTitle, true);
        }

        return (OfficialSteamDiscordAppId, false);
    }

    private async Task EnsureDetectableCatalogLoadedAsync(CancellationToken ct)
    {
        EnsureDetectableDiskCacheLoaded();

        var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        if (_discordIdBySteamApp.Count > 100 && nowSec - _catalogLoadedAtSec < (long)DetectableCacheTtl.TotalSeconds)
            return;

        await _catalogGate.WaitAsync(ct);
        try
        {
            nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            if (_discordIdBySteamApp.Count > 100 && nowSec - _catalogLoadedAtSec < (long)DetectableCacheTtl.TotalSeconds)
                return;

            using var fetchCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
            fetchCts.CancelAfter(TimeSpan.FromSeconds(15));

            using var resp = await _httpClient.GetAsync(DetectableApiUrl, fetchCts.Token);
            if (!resp.IsSuccessStatusCode)
                return;

            await using var stream = await resp.Content.ReadAsStreamAsync(fetchCts.Token);
            using var doc = await JsonDocument.ParseAsync(stream, cancellationToken: fetchCts.Token);
            if (doc.RootElement.ValueKind != JsonValueKind.Array)
                return;

            var byApp = new Dictionary<int, string>();
            var byTitle = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

            foreach (var el in doc.RootElement.EnumerateArray())
            {
                if (!el.TryGetProperty("id", out var idEl) || idEl.ValueKind != JsonValueKind.String)
                    continue;

                var discordId = idEl.GetString();
                if (string.IsNullOrWhiteSpace(discordId))
                    continue;

                if (el.TryGetProperty("name", out var nameEl) && nameEl.ValueKind == JsonValueKind.String)
                {
                    var normName = NormalizeTitle(nameEl.GetString());
                    if (!string.IsNullOrEmpty(normName))
                        byTitle.TryAdd(normName, discordId);
                }

                if (el.TryGetProperty("aliases", out var aliasesEl) && aliasesEl.ValueKind == JsonValueKind.Array)
                {
                    foreach (var al in aliasesEl.EnumerateArray())
                    {
                        if (al.ValueKind == JsonValueKind.String)
                        {
                            var normAlias = NormalizeTitle(al.GetString());
                            if (!string.IsNullOrEmpty(normAlias))
                                byTitle.TryAdd(normAlias, discordId);
                        }
                    }
                }

                if (el.TryGetProperty("third_party_skus", out var skusEl) && skusEl.ValueKind == JsonValueKind.Array)
                {
                    foreach (var sku in skusEl.EnumerateArray())
                    {
                        if (sku.ValueKind != JsonValueKind.Object)
                            continue;

                        var dist = sku.TryGetProperty("distributor", out var dEl) && dEl.ValueKind == JsonValueKind.String
                            ? dEl.GetString()
                            : null;
                        var skuIdStr = sku.TryGetProperty("id", out var sEl) && sEl.ValueKind == JsonValueKind.String
                            ? sEl.GetString()
                            : null;

                        if (string.Equals(dist, "steam", StringComparison.OrdinalIgnoreCase) &&
                            int.TryParse(skuIdStr, out var steamAppId) &&
                            steamAppId > 0)
                        {
                            byApp.TryAdd(steamAppId, discordId);
                        }
                    }
                }
            }

            if (byApp.Count > 0 || byTitle.Count > 0)
            {
                _discordIdBySteamApp = byApp;
                _discordIdByTitle = byTitle;
                _catalogLoadedAtSec = nowSec;
                SaveDetectableCacheToDisk(new DiscordDetectableCacheDocument
                {
                    FetchedAtUnixSec = nowSec,
                    BySteamAppId = byApp,
                    ByNormTitle = byTitle
                });
            }
        }
        catch
        {
            // Non-fatal: falls back to cached disk map or OfficialSteamDiscordAppId
        }
        finally
        {
            _catalogGate.Release();
        }
    }

    private async Task<(bool Ok, string ErrorMessage)> TryConnectAndHandshakeAsync(
        string clientId,
        string language,
        CancellationToken ct)
    {
        for (var i = 0; i <= 9; i++)
        {
            NamedPipeClientStream? candidate = null;
            try
            {
                candidate = new NamedPipeClientStream(".", $"discord-ipc-{i}", PipeDirection.InOut, PipeOptions.Asynchronous);
                await candidate.ConnectAsync(400, ct);

                var handshakeJson = JsonSerializer.Serialize(new
                {
                    v = 1,
                    client_id = clientId
                });

                await WriteFrameAsync(candidate, OpcodeHandshake, handshakeJson, ct);
                var reply = await ReadNextRpcFrameAsync(candidate, TimeSpan.FromSeconds(4), ct);
                if (reply is null)
                {
                    candidate.Dispose();
                    continue;
                }

                var (opcode, payload) = reply.Value;
                if (opcode == OpcodeClose ||
                    payload.Contains("\"code\":4000", StringComparison.OrdinalIgnoreCase) ||
                    payload.Contains("\"evt\":\"ERROR\"", StringComparison.OrdinalIgnoreCase))
                {
                    candidate.Dispose();
                    return (
                        false,
                        language == "en-US"
                            ? "Discord rejected Application ID."
                            : "Discord từ chối Application ID."
                    );
                }

                _pipe = candidate;
                _connectedClientId = clientId;
                _lastPayloadSignature = null;
                return (true, string.Empty);
            }
            catch
            {
                candidate?.Dispose();
            }
        }

        return (
            false,
            language == "en-US"
                ? "Discord Desktop is not running on this PC."
                : "Chưa phát hiện ứng dụng Discord Desktop đang mở trên máy."
        );
    }

    private async Task<bool> SendActivityWithMultiTierFallbackAsync(
        int appId,
        string gameName,
        string detailsText,
        string stateText,
        string imageUrl,
        long startUnixMs,
        bool showButton,
        string language,
        CancellationToken ct)
    {
        var safeDetails = ClampDiscordString(detailsText, gameName);
        var safeState = ClampDiscordString(stateText, "Steam");
        var safeLargeText = ClampDiscordString($"{gameName} (AppID {appId})", gameName);
        var storeUrl = $"https://store.steampowered.com/app/{appId}";
        var btnLabel = language == "en-US" ? "View on Steam" : "Xem trên Steam";

        // Tier 1: Full Rich Presence (Steam Cover Art + Timestamps + Steam Store Button)
        if (showButton)
        {
            var tier1 = new
            {
                type = 0,
                details = safeDetails,
                state = safeState,
                timestamps = new { start = startUnixMs },
                assets = new
                {
                    large_image = imageUrl,
                    large_text = safeLargeText
                },
                buttons = new[]
                {
                    new { label = btnLabel, url = storeUrl }
                }
            };

            var res1 = await SendSetActivityAndVerifyAsync(tier1, ct);
            if (res1 == ActivitySendResult.Accepted)
                return true;
            if (res1 == ActivitySendResult.PipeBroken)
                return false;
        }

        // Tier 2: Without Buttons (some official detectable game SKUs disallow custom URL buttons in RPC)
        var tier2 = new
        {
            type = 0,
            details = safeDetails,
            state = safeState,
            timestamps = new { start = startUnixMs },
            assets = new
            {
                large_image = imageUrl,
                large_text = safeLargeText
            }
        };

        var res2 = await SendSetActivityAndVerifyAsync(tier2, ct);
        if (res2 == ActivitySendResult.Accepted)
            return true;
        if (res2 == ActivitySendResult.PipeBroken)
            return false;

        // Tier 3: Pure Official Game Activity (uses Discord's built-in verified game icon & cover directly!)
        var tier3 = new
        {
            type = 0,
            details = safeDetails,
            state = safeState,
            timestamps = new { start = startUnixMs }
        };

        var res3 = await SendSetActivityAndVerifyAsync(tier3, ct);
        return res3 == ActivitySendResult.Accepted;
    }

    private enum ActivitySendResult
    {
        Accepted,
        RejectedByValidator,
        PipeBroken
    }

    private async Task<ActivitySendResult> SendSetActivityAndVerifyAsync(object activityPayload, CancellationToken ct)
    {
        var pipe = _pipe;
        if (pipe is null || !pipe.IsConnected)
            return ActivitySendResult.PipeBroken;

        try
        {
            var nonce = Guid.NewGuid().ToString("N");
            var frameJson = JsonSerializer.Serialize(new
            {
                cmd = "SET_ACTIVITY",
                args = new
                {
                    pid = Environment.ProcessId,
                    activity = activityPayload
                },
                nonce
            });

            await WriteFrameAsync(pipe, OpcodeFrame, frameJson, ct);

            // Read Discord Desktop's response frame to confirm SET_ACTIVITY did not return evt:"ERROR"!
            var reply = await ReadNextRpcFrameAsync(pipe, TimeSpan.FromSeconds(3), ct);
            if (reply is null)
                return ActivitySendResult.PipeBroken;

            var (opcode, payload) = reply.Value;
            if (opcode == OpcodeClose)
                return ActivitySendResult.PipeBroken;

            if (payload.Contains("\"evt\":\"ERROR\"", StringComparison.OrdinalIgnoreCase))
                return ActivitySendResult.RejectedByValidator;

            return ActivitySendResult.Accepted;
        }
        catch
        {
            return ActivitySendResult.PipeBroken;
        }
    }

    private async Task TrySendClearActivityAsync(CancellationToken ct)
    {
        var pipe = _pipe;
        if (pipe is null || !pipe.IsConnected)
            return;

        try
        {
            var frameJson = JsonSerializer.Serialize(new
            {
                cmd = "SET_ACTIVITY",
                args = new
                {
                    pid = Environment.ProcessId,
                    activity = (object?)null
                },
                nonce = Guid.NewGuid().ToString("N")
            });

            await WriteFrameAsync(pipe, OpcodeFrame, frameJson, ct);
            _ = await ReadNextRpcFrameAsync(pipe, TimeSpan.FromSeconds(1), ct);
        }
        catch
        {
            // Ignore
        }
    }

    private async Task PumpPendingPingFramesAsync(CancellationToken ct)
    {
        var pipe = _pipe;
        if (pipe is null || !pipe.IsConnected)
        {
            DisconnectPipe();
            return;
        }

        try
        {
            while (PeekNamedPipe(pipe.SafePipeHandle, IntPtr.Zero, 0, IntPtr.Zero, out var avail, IntPtr.Zero))
            {
                if (avail < 8)
                    return;

                var frame = await ReadRawFrameAsync(pipe, ct);
                if (frame is null)
                {
                    DisconnectPipe();
                    return;
                }

                var (op, body) = frame.Value;
                if (op == OpcodePing)
                {
                    await WriteFrameAsync(pipe, OpcodePong, body, ct);
                }
                else if (op == OpcodeClose)
                {
                    DisconnectPipe();
                    return;
                }
            }

            // PeekNamedPipe returned false -> remote Discord Desktop closed the pipe
            DisconnectPipe();
        }
        catch
        {
            DisconnectPipe();
        }
    }

    private static async Task<(int Opcode, string Json)?> ReadNextRpcFrameAsync(
        NamedPipeClientStream pipe,
        TimeSpan timeout,
        CancellationToken outerCt)
    {
        using var cts = CancellationTokenSource.CreateLinkedTokenSource(outerCt);
        cts.CancelAfter(timeout);

        while (!cts.Token.IsCancellationRequested)
        {
            var frame = await ReadRawFrameAsync(pipe, cts.Token);
            if (frame is null)
                return null;

            var (opcode, json) = frame.Value;
            if (opcode == OpcodePing)
            {
                await WriteFrameAsync(pipe, OpcodePong, json, cts.Token);
                continue;
            }

            return frame;
        }

        return null;
    }

    private static async Task WriteFrameAsync(Stream pipe, int opcode, string json, CancellationToken ct)
    {
        var body = Encoding.UTF8.GetBytes(json);
        var packet = new byte[8 + body.Length];
        BitConverter.TryWriteBytes(packet.AsSpan(0, 4), opcode);
        BitConverter.TryWriteBytes(packet.AsSpan(4, 4), body.Length);
        Buffer.BlockCopy(body, 0, packet, 8, body.Length);

        await pipe.WriteAsync(packet, ct);
        await pipe.FlushAsync(ct);
    }

    private static async Task<(int Opcode, string Json)?> ReadRawFrameAsync(Stream pipe, CancellationToken ct)
    {
        var header = new byte[8];
        if (!await ReadExactAsync(pipe, header, ct))
            return null;

        var opcode = BitConverter.ToInt32(header, 0);
        var len = BitConverter.ToInt32(header, 4);
        if (len is < 0 or > 1024 * 256)
            return null;

        var body = new byte[len];
        if (len > 0 && !await ReadExactAsync(pipe, body, ct))
            return null;

        return (opcode, Encoding.UTF8.GetString(body));
    }

    private static async Task<bool> ReadExactAsync(Stream stream, byte[] buffer, CancellationToken ct)
    {
        var offset = 0;
        while (offset < buffer.Length)
        {
            var read = await stream.ReadAsync(buffer.AsMemory(offset, buffer.Length - offset), ct);
            if (read <= 0)
                return false;
            offset += read;
        }
        return true;
    }

    private static string SanitizeDiscordImageUrl(string? candidateUrl, int appId)
    {
        var url = candidateUrl;
        if (string.IsNullOrWhiteSpace(url) || !url.StartsWith("https://", StringComparison.OrdinalIgnoreCase))
        {
            return $"https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{appId}/header.jpg";
        }

        // Strip query string (?t=...) to keep asset URL concise and well below Discord's length ceiling
        var qIdx = url.IndexOf('?');
        if (qIdx > 0)
            url = url[..qIdx];

        return url.Length <= 250
            ? url
            : $"https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{appId}/header.jpg";
    }

    private static string ClampDiscordString(string? input, string fallback)
    {
        var s = string.IsNullOrWhiteSpace(input) ? fallback : input.Trim();
        if (s.Length < 2)
            s = s.PadRight(2, ' ');
        if (s.Length > 120)
            s = s[..120];
        return s;
    }

    private static string NormalizeTitle(string? title)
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

    private void EnsureDetectableDiskCacheLoaded()
    {
        if (_diskCacheLoaded)
            return;

        lock (_diskCacheLock)
        {
            if (_diskCacheLoaded)
                return;

            _diskCacheLoaded = true;
            LoadDetectableCacheFromDisk();
        }
    }

    private void LoadDetectableCacheFromDisk()
    {
        if (!File.Exists(_detectableCachePath))
            return;

        try
        {
            using var fs = new FileStream(_detectableCachePath, FileMode.Open, FileAccess.Read, FileShare.Read, bufferSize: 16384);
            var doc = JsonSerializer.Deserialize<DiscordDetectableCacheDocument>(fs, JsonOpts);
            if (doc is null)
                return;

            _discordIdBySteamApp = doc.BySteamAppId ?? [];
            _discordIdByTitle = doc.ByNormTitle ?? new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            _catalogLoadedAtSec = doc.FetchedAtUnixSec;
        }
        catch
        {
            // Ignore corrupted cache
        }
    }

    private void SaveDetectableCacheToDisk(DiscordDetectableCacheDocument doc)
    {
        try
        {
            var tmp = $"{_detectableCachePath}.{Guid.NewGuid():N}.tmp";
            using (var fs = new FileStream(tmp, FileMode.Create, FileAccess.Write, FileShare.None, bufferSize: 16384))
            {
                JsonSerializer.Serialize(fs, doc, JsonOpts);
            }
            File.Move(tmp, _detectableCachePath, overwrite: true);
        }
        catch
        {
            // Ignore disk write contention
        }
    }

    private void ClearAndClosePipe()
    {
        try
        {
            if (_pipe is { IsConnected: true })
            {
                using var cts = new CancellationTokenSource(TimeSpan.FromMilliseconds(450));
                TrySendClearActivityAsync(cts.Token).GetAwaiter().GetResult();
            }
        }
        catch
        {
            // Ignore
        }
        finally
        {
            DisconnectPipe();
        }
    }

    private void DisconnectPipe()
    {
        try { _pipe?.Dispose(); } catch { }
        _pipe = null;
        _connectedClientId = null;
        _lastPayloadSignature = null;
    }

    private void UpdateStatus(bool enabled, bool connected, int? appId, string? gameName, string message)
    {
        lock (_stateLock)
        {
            _status = new DiscordRpcStatus
            {
                Enabled = enabled,
                Connected = connected,
                ActiveGameAppId = appId,
                ActiveGameName = gameName,
                StatusMessage = message
            };
        }
    }

    public void Dispose()
    {
        try { _loopCts.Cancel(); } catch { }
        ClearAndClosePipe();
        _loopCts.Dispose();
        _wakeSignal.Dispose();
        _catalogGate.Dispose();
    }
}
