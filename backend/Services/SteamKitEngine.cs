// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room SteamKit2 3.4.0 CM Session, QR/Guard Auth, Multi-Game Idling & Live SAM Engine

using System.Collections.Concurrent;
using SteamKit2;
using SteamKit2.Authentication;
using SteamKit2.Internal;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

internal sealed class SamUserStatsMsgHandler : ClientMsgHandler
{
    private readonly ConcurrentDictionary<ulong, TaskCompletionSource<CMsgClientGetUserStatsResponse>> _pendingGetByJob = new();
    private readonly ConcurrentDictionary<ulong, TaskCompletionSource<CMsgClientGetUserStatsResponse>> _pendingGetByGame = new();
    private readonly ConcurrentDictionary<ulong, TaskCompletionSource<CMsgClientStoreUserStatsResponse>> _pendingStoreByJob = new();
    private readonly ConcurrentDictionary<ulong, TaskCompletionSource<CMsgClientStoreUserStatsResponse>> _pendingStoreByGame = new();

    public Task<CMsgClientGetUserStatsResponse> WaitGetStatsAsync(ulong jobId, ulong gameId, CancellationToken ct)
    {
        var tcs = new TaskCompletionSource<CMsgClientGetUserStatsResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        _pendingGetByJob[jobId] = tcs;
        _pendingGetByGame[gameId] = tcs;
        ct.Register(() =>
        {
            _pendingGetByJob.TryRemove(jobId, out _);
            if (_pendingGetByGame.TryRemove(gameId, out var existing))
                existing.TrySetCanceled(ct);
            else
                tcs.TrySetCanceled(ct);
        });
        return tcs.Task;
    }

    public Task<CMsgClientStoreUserStatsResponse> WaitStoreStatsAsync(ulong jobId, ulong gameId, CancellationToken ct)
    {
        var tcs = new TaskCompletionSource<CMsgClientStoreUserStatsResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        _pendingStoreByJob[jobId] = tcs;
        _pendingStoreByGame[gameId] = tcs;
        ct.Register(() =>
        {
            _pendingStoreByJob.TryRemove(jobId, out _);
            if (_pendingStoreByGame.TryRemove(gameId, out var existing))
                existing.TrySetCanceled(ct);
            else
                tcs.TrySetCanceled(ct);
        });
        return tcs.Task;
    }

    public override void HandleMsg(IPacketMsg packetMsg)
    {
        if (packetMsg is null)
            return;

        if (packetMsg.MsgType == EMsg.ClientGetUserStatsResponse)
        {
            var msg = new ClientMsgProtobuf<CMsgClientGetUserStatsResponse>(packetMsg);
            TaskCompletionSource<CMsgClientGetUserStatsResponse>? tcs = null;

            var targetJob = msg.TargetJobID.Value;
            if (targetJob != 0 && _pendingGetByJob.TryRemove(targetJob, out var byJob))
            {
                tcs = byJob;
            }
            if (_pendingGetByGame.TryRemove(msg.Body.game_id, out var byGame))
            {
                tcs ??= byGame;
            }
            if (tcs is null && _pendingGetByJob.Count == 1)
            {
                var singleKey = _pendingGetByJob.Keys.FirstOrDefault();
                if (singleKey != 0 && _pendingGetByJob.TryRemove(singleKey, out var fallback))
                    tcs = fallback;
            }

            tcs?.TrySetResult(msg.Body);
        }
        else if (packetMsg.MsgType == EMsg.ClientStoreUserStatsResponse)
        {
            var msg = new ClientMsgProtobuf<CMsgClientStoreUserStatsResponse>(packetMsg);
            TaskCompletionSource<CMsgClientStoreUserStatsResponse>? tcs = null;

            var targetJob = msg.TargetJobID.Value;
            if (targetJob != 0 && _pendingStoreByJob.TryRemove(targetJob, out var byJob))
            {
                tcs = byJob;
            }
            if (_pendingStoreByGame.TryRemove(msg.Body.game_id, out var byGame))
            {
                tcs ??= byGame;
            }
            if (tcs is null && _pendingStoreByJob.Count == 1)
            {
                var singleKey = _pendingStoreByJob.Keys.FirstOrDefault();
                if (singleKey != 0 && _pendingStoreByJob.TryRemove(singleKey, out var fallback))
                    tcs = fallback;
            }

            tcs?.TrySetResult(msg.Body);
        }
    }
}

internal sealed class PendingQrAuthContext : IDisposable
{
    private readonly object _sync = new();
    public string SessionId { get; init; } = Guid.NewGuid().ToString("N");
    public CancellationTokenSource Cts { get; } = new();
    public SteamClient? EphemeralClient { get; set; }
    private QrSessionStatusDto _status = QrSessionStatusDto.Waiting(string.Empty);
    private string _initialUrl = string.Empty;
    private int _urlChangeCount;

    public QrSessionStatusDto GetStatus()
    {
        lock (_sync)
        {
            return _status;
        }
    }

    public void SetInitialUrl(string url)
    {
        lock (_sync)
        {
            _initialUrl = url;
            _status = QrSessionStatusDto.Waiting(url);
        }
    }

    public void OnChallengeUrlChanged(string newUrl)
    {
        lock (_sync)
        {
            if (_status.State is "approved" or "expired" or "error")
                return;

            _urlChangeCount++;
            // Keep current waiting/scanned state with updated QR challenge URL
            _status = _status.State == "scanned"
                ? QrSessionStatusDto.Scanned(newUrl)
                : QrSessionStatusDto.Waiting(newUrl);
        }
    }

    public void MarkScanned(string currentUrl)
    {
        lock (_sync)
        {
            if (_status.State is "waiting")
                _status = QrSessionStatusDto.Scanned(string.IsNullOrEmpty(currentUrl) ? _initialUrl : currentUrl);
        }
    }

    public void SetTerminalStatus(QrSessionStatusDto terminal)
    {
        lock (_sync)
        {
            _status = terminal;
        }
    }

    public void Dispose()
    {
        try { Cts.Cancel(); } catch { }
        try { EphemeralClient?.Disconnect(); } catch { }
        Cts.Dispose();
    }
}

internal sealed class InteractiveGuardAuthenticator : IAuthenticator, IDisposable
{
    public string PendingId { get; } = Guid.NewGuid().ToString("N");
    public string Username { get; }
    public CancellationTokenSource Cts { get; } = new();
    public SteamClient? EphemeralClient { get; set; }
    public CredentialsAuthSession? AuthSession { get; set; }

    private readonly object _sync = new();
    private TaskCompletionSource<(string GuardKind, string? Hint)> _promptSignal =
        new(TaskCreationOptions.RunContinuationsAsynchronously);
    private TaskCompletionSource<string>? _codeInputTcs;

    public TaskCompletionSource<AccountProfile> CompletedAccountTcs { get; } =
        new(TaskCreationOptions.RunContinuationsAsynchronously);

    public string CurrentGuardKind { get; private set; } = "device_code";

    public InteractiveGuardAuthenticator(string username)
    {
        Username = username;
    }

    public Task<(string GuardKind, string? Hint)> WaitForNextPromptAsync()
    {
        lock (_sync)
        {
            return _promptSignal.Task;
        }
    }

    public void ProvideGuardCode(string code)
    {
        TaskCompletionSource<string>? codeTcs;
        lock (_sync)
        {
            codeTcs = _codeInputTcs;
            _promptSignal = new TaskCompletionSource<(string GuardKind, string? Hint)>(
                TaskCreationOptions.RunContinuationsAsynchronously);
        }
        codeTcs?.TrySetResult(code);
    }

    public async Task<string> GetDeviceCodeAsync(bool previousCodeWasIncorrect)
    {
        TaskCompletionSource<string> codeTcs;
        TaskCompletionSource<(string, string?)> signal;
        lock (_sync)
        {
            CurrentGuardKind = "device_code";
            codeTcs = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
            _codeInputTcs = codeTcs;
            signal = _promptSignal;
        }

        var hint = previousCodeWasIncorrect
            ? "Mã Steam Guard không chính xác, vui lòng nhập mã mới."
            : "Nhập mã Steam Guard 5 ký tự từ ứng dụng Steam Mobile.";
        signal.TrySetResult(("device_code", hint));

        using var reg = Cts.Token.Register(() => codeTcs.TrySetCanceled(Cts.Token));
        return await codeTcs.Task;
    }

    public async Task<string> GetEmailCodeAsync(string email, bool previousCodeWasIncorrect)
    {
        TaskCompletionSource<string> codeTcs;
        TaskCompletionSource<(string, string?)> signal;
        lock (_sync)
        {
            CurrentGuardKind = "email_code";
            codeTcs = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
            _codeInputTcs = codeTcs;
            signal = _promptSignal;
        }

        var hint = previousCodeWasIncorrect
            ? $"Mã email trước đó không đúng ({email})."
            : email;
        signal.TrySetResult(("email_code", hint));

        using var reg = Cts.Token.Register(() => codeTcs.TrySetCanceled(Cts.Token));
        return await codeTcs.Task;
    }

    public Task<bool> AcceptDeviceConfirmationAsync()
    {
        TaskCompletionSource<(string, string?)> signal;
        lock (_sync)
        {
            CurrentGuardKind = "device_confirm";
            signal = _promptSignal;
        }

        signal.TrySetResult(("device_confirm", "Chấp thuận đăng nhập trên Steam Mobile hoặc nhập mã Guard 5 ký tự."));
        return Task.FromResult(true);
    }

    public void Dispose()
    {
        try { Cts.Cancel(); } catch { }
        try { EphemeralClient?.Disconnect(); } catch { }
        Cts.Dispose();
    }
}

internal sealed class CachedSamSessionState
{
    public uint CrcStats { get; set; }
    public ParsedSamSchema Schema { get; set; } = new();
    public Dictionary<uint, uint> RawStats { get; set; } = [];
    public Dictionary<(uint StatId, int BitIndex), long> UnlockTimes { get; set; } = [];
}

public sealed class SteamKitEngine : IDisposable
{
    private readonly StorageService _storage;
    private readonly LocalSteamService _localSteam;
    private readonly SamSchemaParser _samParser;
    private readonly ArtworkResolverService _artwork;

    private const int MaxSteamConcurrentSlots = 32;
    private static readonly TimeSpan BatchRotationInterval = TimeSpan.FromMinutes(15);
    private static readonly TimeSpan IdlingHeartbeatInterval = TimeSpan.FromSeconds(45);

    private readonly SemaphoreSlim _sessionGate = new(1, 1);
    private readonly SemaphoreSlim _samGate = new(1, 1);
    private readonly object _idlingLock = new();

    private readonly ConcurrentDictionary<string, PendingQrAuthContext> _qrSessions = new();
    private readonly ConcurrentDictionary<string, InteractiveGuardAuthenticator> _pendingGuards = new();
    private readonly ConcurrentDictionary<string, List<GameItem>> _memoryGamesCache = new(StringComparer.OrdinalIgnoreCase);
    private readonly ConcurrentDictionary<(string SteamId, int AppId), CachedSamSessionState> _cmSamCache = new();
    private readonly ConcurrentDictionary<int, byte> _licensedAppIds = new();
    private readonly ConcurrentDictionary<int, byte> _requestedFreeLicenseApps = new();

    // Active SteamKit CM connection state
    private SteamClient? _steamClient;
    private CallbackManager? _callbackManager;
    private SteamUser? _steamUser;
    private SteamFriends? _steamFriends;
    private SteamApps? _steamApps;
    private SteamUnifiedMessages? _steamUnified;
    private SamUserStatsMsgHandler? _statsHandler;
    private CancellationTokenSource? _pumpCts;
    private List<SteamApps.LicenseListCallback.License> _ownedLicenses = [];
    private volatile bool _isCmLoggedOn;
    private volatile bool _intentionalDisconnect;
    private volatile bool _playingSessionBlocked;
    private int _reconnectInFlight;
    private string? _lastCmUsername;
    private string? _lastCmRefreshToken;

    private AccountProfile? _activeAccount;

    // Multi-source unlimited idling pool + smart 32-slot batch rotation
    private readonly List<int> _manualIdlingApps = [];
    private readonly List<int> _unlockerOverlayApps = [];
    private readonly List<int> _farmerOverlayApps = [];
    private readonly Dictionary<int, long> _idlingStartedAtMs = [];
    private int _batchRotationIndex;
    private long _nextRotationAtUnixMs;

    public SteamKitEngine(
        StorageService storage,
        LocalSteamService localSteam,
        SamSchemaParser samParser,
        ArtworkResolverService artwork)
    {
        _storage = storage;
        _localSteam = localSteam;
        _samParser = samParser;
        _artwork = artwork;
    }

    public AccountProfile? GetActiveAccount() => _activeAccount is null
        ? null
        : new AccountProfile
        {
            Key = _activeAccount.Key,
            Mode = _activeAccount.Mode,
            SteamId = _activeAccount.SteamId,
            Username = _activeAccount.Username,
            PersonaName = _activeAccount.PersonaName,
            AvatarUrl = _activeAccount.AvatarUrl,
            PersonaState = _activeAccount.PersonaState,
            CustomStatus = _activeAccount.CustomStatus
        };

    public List<AccountProfile> GetSavedAccounts() => _storage.GetSavedAccountProfiles();

    public bool IsCmLoggedOn => _isCmLoggedOn && _activeAccount?.Mode == AuthModes.SteamKit;

    public async Task InitializeAndAutoResumeAsync()
    {
        var activeKey = _storage.GetActiveAccountKey();
        if (string.IsNullOrWhiteSpace(activeKey))
            return;

        var record = _storage.GetStoredAccount(activeKey);
        if (record is null)
            return;

        try
        {
            if (string.Equals(record.Mode, AuthModes.Local, StringComparison.OrdinalIgnoreCase))
            {
                await SelectLocalAccountAsync(record.SteamId);
            }
            else
            {
                var refreshToken = _storage.DecryptRefreshToken(record);
                if (!string.IsNullOrWhiteSpace(refreshToken))
                {
                    await LogOnWithRefreshTokenAsync(record.Username, refreshToken, record.ToProfile());
                }
            }

            var (autoIds, autoEnabled) = _storage.GetAutoIdleConfig();
            if (autoEnabled && autoIds.Count > 0 && _activeAccount is not null)
            {
                SetIdlingApps(autoIds);
            }
        }
        catch
        {
            // If stored token expired or network offline on boot, keep account in saved list cleanly
        }
    }

    // =========================================================================
    // 1. QR LOGIN
    // =========================================================================

    public async Task<QrSessionStartResponse> StartQrLoginAsync()
    {
        // Clean up older expired QR contexts
        foreach (var kv in _qrSessions.ToArray())
        {
            var st = kv.Value.GetStatus().State;
            if (st is "approved" or "expired" or "error")
            {
                if (_qrSessions.TryRemove(kv.Key, out var old))
                    old.Dispose();
            }
        }

        var ctx = new PendingQrAuthContext();
        var client = new SteamClient();
        var mgr = new CallbackManager(client);
        ctx.EphemeralClient = client;

        var connectedTcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var subConn = mgr.Subscribe<SteamClient.ConnectedCallback>(_ => connectedTcs.TrySetResult(true));
        using var subDisc = mgr.Subscribe<SteamClient.DisconnectedCallback>(_ =>
        {
            if (!connectedTcs.Task.IsCompleted)
                connectedTcs.TrySetException(new IOException("Không thể kết nối máy chủ Steam CM."));
        });

        _ = Task.Run(() =>
        {
            while (!ctx.Cts.Token.IsCancellationRequested)
            {
                try
                {
                    mgr.RunWaitCallbacks(TimeSpan.FromMilliseconds(500));
                }
                catch
                {
                    if (ctx.Cts.Token.IsCancellationRequested)
                        break;
                }
            }
        });

        client.Connect();
        using (var connectTimeout = new CancellationTokenSource(TimeSpan.FromSeconds(12)))
        {
            await using var reg = connectTimeout.Token.Register(() =>
                connectedTcs.TrySetException(new TimeoutException("Hết thời gian kết nối máy chủ Steam CM.")));
            await connectedTcs.Task;
        }

        var qrAuth = await client.Authentication.BeginAuthSessionViaQRAsync(new AuthSessionDetails
        {
            DeviceFriendlyName = "Ultra Steam Manager",
            IsPersistentSession = true
        });

        ctx.SetInitialUrl(qrAuth.ChallengeURL);
        qrAuth.ChallengeURLChanged = () => ctx.OnChallengeUrlChanged(qrAuth.ChallengeURL);
        _qrSessions[ctx.SessionId] = ctx;

        // Start background QR poll task
        _ = Task.Run(async () =>
        {
            var startedAt = DateTimeOffset.UtcNow;
            try
            {
                while (!ctx.Cts.Token.IsCancellationRequested)
                {
                    if (DateTimeOffset.UtcNow - startedAt > TimeSpan.FromMinutes(3))
                    {
                        ctx.SetTerminalStatus(QrSessionStatusDto.Expired("Mã QR đã hết hạn. Vui lòng tạo mã mới."));
                        break;
                    }

                    var poll = await qrAuth.PollAuthSessionStatusAsync();
                    if (poll is not null && !string.IsNullOrWhiteSpace(poll.RefreshToken))
                    {
                        ctx.MarkScanned(qrAuth.ChallengeURL);
                        var profile = await LogOnWithRefreshTokenAsync(poll.AccountName, poll.RefreshToken, null);
                        ctx.SetTerminalStatus(QrSessionStatusDto.Approved(profile));
                        break;
                    }

                    var delaySec = Math.Clamp(qrAuth.PollingInterval.TotalSeconds, 2.0, 5.0);
                    await Task.Delay(TimeSpan.FromSeconds(delaySec), ctx.Cts.Token);
                }
            }
            catch (OperationCanceledException)
            {
                ctx.SetTerminalStatus(QrSessionStatusDto.Expired("Đã hủy phiên đăng nhập QR."));
            }
            catch (AuthenticationException authEx)
            {
                if (authEx.Result is EResult.Expired or EResult.FileNotFound or EResult.Timeout)
                    ctx.SetTerminalStatus(QrSessionStatusDto.Expired("Mã QR đã hết hạn."));
                else
                    ctx.SetTerminalStatus(QrSessionStatusDto.Error($"Lỗi xác thực Steam: {authEx.Result}"));
            }
            catch (Exception ex)
            {
                ctx.SetTerminalStatus(QrSessionStatusDto.Error(ex.Message));
            }
            finally
            {
                try { client.Disconnect(); } catch { }
            }
        });

        return new QrSessionStartResponse
        {
            SessionId = ctx.SessionId,
            ChallengeUrl = qrAuth.ChallengeURL
        };
    }

    public QrSessionStatusDto GetQrSessionStatus(string sessionId)
    {
        if (_qrSessions.TryGetValue(sessionId, out var ctx))
            return ctx.GetStatus();

        return QrSessionStatusDto.Expired("Không tìm thấy phiên QR hoặc phiên đã hết hạn.");
    }

    public void CancelQrSession(string sessionId)
    {
        if (_qrSessions.TryRemove(sessionId, out var ctx))
        {
            ctx.SetTerminalStatus(QrSessionStatusDto.Expired("Đã hủy phiên QR."));
            ctx.Dispose();
        }
    }

    // =========================================================================
    // 2. CREDENTIALS + STEAM GUARD LOGIN
    // =========================================================================

    public async Task<object> LoginWithCredentialsAsync(string username, string password)
    {
        if (string.IsNullOrWhiteSpace(username) || string.IsNullOrWhiteSpace(password))
            return ErrorLoginResponse.Create("Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu Steam.");

        var authenticator = new InteractiveGuardAuthenticator(username.Trim());
        var client = new SteamClient();
        var mgr = new CallbackManager(client);
        authenticator.EphemeralClient = client;

        var connectedTcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var subConn = mgr.Subscribe<SteamClient.ConnectedCallback>(_ => connectedTcs.TrySetResult(true));
        using var subDisc = mgr.Subscribe<SteamClient.DisconnectedCallback>(_ =>
        {
            if (!connectedTcs.Task.IsCompleted)
                connectedTcs.TrySetException(new IOException("Không thể kết nối tới Steam CM."));
        });

        _ = Task.Run(() =>
        {
            while (!authenticator.Cts.Token.IsCancellationRequested)
            {
                try
                {
                    mgr.RunWaitCallbacks(TimeSpan.FromMilliseconds(500));
                }
                catch
                {
                    if (authenticator.Cts.Token.IsCancellationRequested)
                        break;
                }
            }
        });

        try
        {
            client.Connect();
            using (var connectTimeout = new CancellationTokenSource(TimeSpan.FromSeconds(12)))
            {
                await using var reg = connectTimeout.Token.Register(() =>
                    connectedTcs.TrySetException(new TimeoutException("Hết thời gian kết nối tới Steam CM.")));
                await connectedTcs.Task;
            }

            var promptWaitTask = authenticator.WaitForNextPromptAsync();
            var credSession = await client.Authentication.BeginAuthSessionViaCredentialsAsync(new AuthSessionDetails
            {
                Username = username.Trim(),
                Password = password,
                IsPersistentSession = true,
                DeviceFriendlyName = "Ultra Steam Manager",
                Authenticator = authenticator
            });

            authenticator.AuthSession = credSession;
            _pendingGuards[authenticator.PendingId] = authenticator;

            // Start background polling for final AuthPollResult
            _ = Task.Run(async () =>
            {
                try
                {
                    var pollResult = await credSession.PollingWaitForResultAsync(authenticator.Cts.Token);
                    var account = await LogOnWithRefreshTokenAsync(
                        string.IsNullOrWhiteSpace(pollResult.AccountName) ? authenticator.Username : pollResult.AccountName,
                        pollResult.RefreshToken,
                        null);
                    authenticator.CompletedAccountTcs.TrySetResult(account);
                }
                catch (AuthenticationException authEx)
                {
                    authenticator.CompletedAccountTcs.TrySetException(
                        new InvalidOperationException(TranslateAuthError(authEx.Result, authEx.Message)));
                }
                catch (Exception ex)
                {
                    authenticator.CompletedAccountTcs.TrySetException(ex);
                }
                finally
                {
                    _pendingGuards.TryRemove(authenticator.PendingId, out _);
                    authenticator.Dispose();
                }
            });

            var completedFirst = await Task.WhenAny(authenticator.CompletedAccountTcs.Task, promptWaitTask);
            if (completedFirst == authenticator.CompletedAccountTcs.Task)
            {
                var account = await authenticator.CompletedAccountTcs.Task;
                return AuthenticatedLoginResponse.From(account);
            }

            var (guardKind, hint) = await promptWaitTask;
            return GuardRequiredLoginResponse.Create(authenticator.PendingId, guardKind, hint);
        }
        catch (AuthenticationException authEx)
        {
            _pendingGuards.TryRemove(authenticator.PendingId, out _);
            authenticator.Dispose();
            return ErrorLoginResponse.Create(TranslateAuthError(authEx.Result, authEx.Message));
        }
        catch (Exception ex)
        {
            _pendingGuards.TryRemove(authenticator.PendingId, out _);
            authenticator.Dispose();
            return ErrorLoginResponse.Create(ex.Message);
        }
    }

    public async Task<object> SubmitGuardCodeAsync(string pendingId, string? code)
    {
        if (string.IsNullOrWhiteSpace(pendingId) || !_pendingGuards.TryGetValue(pendingId, out var authenticator))
        {
            return ErrorLoginResponse.Create("Phiên xác thực Steam Guard không tồn tại hoặc đã hoàn tất.");
        }

        var trimmedCode = code?.Trim() ?? string.Empty;

        try
        {
            if (authenticator.CurrentGuardKind == "device_confirm")
            {
                // If user typed a 5-char Guard code instead of tapping Approve on mobile, send it directly!
                if (!string.IsNullOrEmpty(trimmedCode) && authenticator.AuthSession is not null)
                {
                    await authenticator.AuthSession.SendSteamGuardCodeAsync(
                        trimmedCode,
                        EAuthSessionGuardType.k_EAuthSessionGuardType_DeviceCode);
                }

                using var waitCts = new CancellationTokenSource(TimeSpan.FromSeconds(25));
                var timeoutTask = Task.Delay(Timeout.Infinite, waitCts.Token);
                var finished = await Task.WhenAny(authenticator.CompletedAccountTcs.Task, timeoutTask);
                if (finished == authenticator.CompletedAccountTcs.Task)
                {
                    var account = await authenticator.CompletedAccountTcs.Task;
                    return AuthenticatedLoginResponse.From(account);
                }

                return GuardRequiredLoginResponse.Create(
                    authenticator.PendingId,
                    "device_confirm",
                    "Đang chờ xác nhận trên ứng dụng Steam Mobile...");
            }

            if (string.IsNullOrEmpty(trimmedCode))
                return ErrorLoginResponse.Create("Vui lòng nhập mã Steam Guard.");

            var nextPromptTask = authenticator.WaitForNextPromptAsync();
            authenticator.ProvideGuardCode(trimmedCode);

            var winner = await Task.WhenAny(authenticator.CompletedAccountTcs.Task, nextPromptTask);
            if (winner == authenticator.CompletedAccountTcs.Task)
            {
                var account = await authenticator.CompletedAccountTcs.Task;
                return AuthenticatedLoginResponse.From(account);
            }

            var (guardKind, hint) = await nextPromptTask;
            return GuardRequiredLoginResponse.Create(authenticator.PendingId, guardKind, hint);
        }
        catch (AuthenticationException authEx)
        {
            return ErrorLoginResponse.Create(TranslateAuthError(authEx.Result, authEx.Message));
        }
        catch (Exception ex)
        {
            return ErrorLoginResponse.Create(ex.Message);
        }
    }

    // =========================================================================
    // 3. LOCAL MODE, SESSION RESUME, SWITCH & LOGOUT
    // =========================================================================

    public async Task<AccountProfile> SelectLocalAccountAsync(string steamId)
    {
        if (string.IsNullOrWhiteSpace(steamId))
            throw new ArgumentException("SteamID không hợp lệ.");

        await _sessionGate.WaitAsync();
        try
        {
            TearDownActiveCmConnectionLocked();

            var candidates = await _localSteam.GetLocalAccountCandidatesAsync();
            var match = candidates.FirstOrDefault(c =>
                string.Equals(c.SteamId, steamId.Trim(), StringComparison.OrdinalIgnoreCase));

            string persona = match?.PersonaName ?? steamId;
            string username = match?.AccountName ?? steamId;
            string? avatar = match?.AvatarUrl;

            if (string.IsNullOrWhiteSpace(avatar))
            {
                var (xmlPersona, xmlAvatar) = await _localSteam.FetchCommunityProfileXmlAsync(steamId);
                if (!string.IsNullOrWhiteSpace(xmlPersona) && (persona == steamId || string.IsNullOrWhiteSpace(persona)))
                    persona = xmlPersona;
                avatar = xmlAvatar;
            }

            var key = $"{AuthModes.Local}:{steamId.Trim()}";
            var existing = _storage.GetStoredAccount(key);
            var profile = new AccountProfile
            {
                Key = key,
                Mode = AuthModes.Local,
                SteamId = steamId.Trim(),
                Username = string.IsNullOrWhiteSpace(username) ? persona : username,
                PersonaName = string.IsNullOrWhiteSpace(persona) ? steamId.Trim() : persona,
                AvatarUrl = avatar,
                PersonaState = existing?.PersonaState ?? PersonaStates.Online,
                CustomStatus = existing?.CustomStatus
            };

            var saved = _storage.UpsertAccount(profile, plainRefreshToken: null, setActive: true);
            _activeAccount = saved;

            // Pre-warm local+remote games library + 4-tier artwork immediately
            var prefs = _storage.GetPreferences();
            var games = await _localSteam.LoadMergedLocalGamesAsync(saved.SteamId, prefs.SteamWebApiKey);
            await _artwork.EnrichGamesAsync(games);
            _memoryGamesCache[saved.SteamId] = games;
            _storage.SaveCachedGames(saved.SteamId, games);

            return saved;
        }
        finally
        {
            _sessionGate.Release();
        }
    }

    public async Task<AccountProfile?> SwitchAccountAsync(string key)
    {
        var stored = _storage.GetStoredAccount(key);
        if (stored is null)
            return null;

        ClearAllIdlingInternal();

        if (string.Equals(stored.Mode, AuthModes.Local, StringComparison.OrdinalIgnoreCase))
        {
            return await SelectLocalAccountAsync(stored.SteamId);
        }

        var token = _storage.DecryptRefreshToken(stored);
        if (string.IsNullOrWhiteSpace(token))
            throw new InvalidOperationException("Phiên đăng nhập đã hết hạn, vui lòng đăng nhập lại.");

        return await LogOnWithRefreshTokenAsync(stored.Username, token, stored.ToProfile());
    }

    public async Task<AccountProfile?> LogoutAccountAsync(string key)
    {
        var wasActive = _activeAccount is not null &&
                        string.Equals(_activeAccount.Key, key, StringComparison.OrdinalIgnoreCase);

        _storage.RemoveAccount(key);

        if (wasActive)
        {
            ClearAllIdlingInternal();
            await _sessionGate.WaitAsync();
            try
            {
                TearDownActiveCmConnectionLocked();
                _activeAccount = null;
            }
            finally
            {
                _sessionGate.Release();
            }

            var nextKey = _storage.GetActiveAccountKey();
            if (!string.IsNullOrWhiteSpace(nextKey))
            {
                try
                {
                    return await SwitchAccountAsync(nextKey);
                }
                catch
                {
                    return null;
                }
            }
        }

        return GetActiveAccount();
    }

    private async Task<AccountProfile> LogOnWithRefreshTokenAsync(
        string username,
        string refreshToken,
        AccountProfile? existingHint)
    {
        await _sessionGate.WaitAsync();
        try
        {
            TearDownActiveCmConnectionLocked();
            _intentionalDisconnect = false;
            _lastCmUsername = username;
            _lastCmRefreshToken = refreshToken;

            var client = new SteamClient();
            var statsHandler = new SamUserStatsMsgHandler();
            client.AddHandler(statsHandler);

            var mgr = new CallbackManager(client);
            var steamUser = client.GetHandler<SteamUser>()!;
            var steamFriends = client.GetHandler<SteamFriends>()!;
            var steamApps = client.GetHandler<SteamApps>()!;
            var steamUnified = client.GetHandler<SteamUnifiedMessages>();
            var pumpCts = new CancellationTokenSource();

            var loggedOnTcs = new TaskCompletionSource<SteamUser.LoggedOnCallback>(TaskCreationOptions.RunContinuationsAsynchronously);
            var personaTcs = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);

            mgr.Subscribe<SteamClient.ConnectedCallback>(_ =>
            {
                steamUser.LogOn(new SteamUser.LogOnDetails
                {
                    Username = username,
                    AccessToken = refreshToken,
                    ShouldRememberPassword = true,
                    ClientOSType = EOSType.Windows10
                });
            });

            mgr.Subscribe<SteamClient.DisconnectedCallback>(_ =>
            {
                _isCmLoggedOn = false;
                if (!loggedOnTcs.Task.IsCompleted)
                {
                    loggedOnTcs.TrySetException(new IOException("Kết nối tới máy chủ Steam bị ngắt."));
                    return;
                }

                // Unexpected socket drop after login -> schedule automatic background CM reconnect!
                if (!_intentionalDisconnect && !pumpCts.IsCancellationRequested)
                {
                    ScheduleAutoReconnect();
                }
            });

            mgr.Subscribe<SteamUser.LoggedOnCallback>(cb =>
            {
                if (cb.Result == EResult.OK)
                {
                    _isCmLoggedOn = true;
                    loggedOnTcs.TrySetResult(cb);
                }
                else
                {
                    loggedOnTcs.TrySetException(
                        new InvalidOperationException(TranslateAuthError(cb.Result, cb.ExtendedResult.ToString())));
                }
            });

            mgr.Subscribe<SteamUser.PlayingSessionStateCallback>(cb =>
            {
                _playingSessionBlocked = cb.PlayingBlocked;
            });

            mgr.Subscribe<SteamUser.AccountInfoCallback>(cb =>
            {
                if (!string.IsNullOrWhiteSpace(cb.PersonaName))
                    personaTcs.TrySetResult(cb.PersonaName);
            });

            mgr.Subscribe<SteamApps.LicenseListCallback>(cb =>
            {
                if (cb.Result == EResult.OK)
                {
                    _ownedLicenses = cb.LicenseList.ToList();
                }
            });

            _steamClient = client;
            _callbackManager = mgr;
            _steamUser = steamUser;
            _steamFriends = steamFriends;
            _steamApps = steamApps;
            _steamUnified = steamUnified;
            _statsHandler = statsHandler;
            _pumpCts = pumpCts;
            _ownedLicenses = [];
            _playingSessionBlocked = false;

            // Background callback, anti-away, 45s idling keep-alive heartbeat & 15m smart batch rotation pump
            _ = Task.Run(() =>
            {
                var lastAntiAwayTick = DateTimeOffset.UtcNow;
                var lastIdlingHeartbeatTick = DateTimeOffset.UtcNow;
                while (!pumpCts.Token.IsCancellationRequested)
                {
                    try
                    {
                        mgr.RunWaitCallbacks(TimeSpan.FromMilliseconds(500));

                        if (_isCmLoggedOn)
                        {
                            var nowUtc = DateTimeOffset.UtcNow;
                            if (nowUtc - lastAntiAwayTick > TimeSpan.FromSeconds(45))
                            {
                                lastAntiAwayTick = nowUtc;
                                var prefs = _storage.GetPreferences();
                                if (prefs.AntiAway && _activeAccount is not null)
                                {
                                    steamFriends.SetPersonaState(MapToSteamPersonaState(_activeAccount.PersonaState));
                                }
                            }

                            if (nowUtc - lastIdlingHeartbeatTick > IdlingHeartbeatInterval)
                            {
                                lastIdlingHeartbeatTick = nowUtc;
                                TickIdlingRotationAndHeartbeat();
                            }
                        }
                    }
                    catch
                    {
                        if (pumpCts.Token.IsCancellationRequested)
                            break;
                    }
                }
            });

            client.Connect();

            SteamUser.LoggedOnCallback loggedOn;
            using (var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20)))
            {
                await using var reg = timeout.Token.Register(() =>
                    loggedOnTcs.TrySetException(new TimeoutException("Hết thời gian đăng nhập Steam CM.")));
                loggedOn = await loggedOnTcs.Task;
            }

            var steamIdStr = loggedOn.ClientSteamID?.ConvertToUInt64().ToString() ?? existingHint?.SteamId ?? string.Empty;
            var key = $"{AuthModes.SteamKit}:{steamIdStr}";
            var stored = _storage.GetStoredAccount(key);

            var targetState = PersonaStates.Normalize(existingHint?.PersonaState ?? stored?.PersonaState ?? PersonaStates.Online);
            var customStatus = existingHint?.CustomStatus ?? stored?.CustomStatus;

            steamFriends.SetPersonaState(MapToSteamPersonaState(targetState));

            // Wait briefly for AccountInfoCallback + enrich avatar via Steam Community XML
            var xmlTask = _localSteam.FetchCommunityProfileXmlAsync(steamIdStr);
            await Task.WhenAny(personaTcs.Task, Task.Delay(1200));

            var resolvedPersona = personaTcs.Task.IsCompletedSuccessfully
                ? personaTcs.Task.Result
                : steamFriends.GetPersonaName();

            var (xmlPersona, xmlAvatar) = await xmlTask;
            if (string.IsNullOrWhiteSpace(resolvedPersona))
                resolvedPersona = xmlPersona ?? existingHint?.PersonaName ?? stored?.PersonaName ?? username;

            var profile = new AccountProfile
            {
                Key = key,
                Mode = AuthModes.SteamKit,
                SteamId = steamIdStr,
                Username = username,
                PersonaName = resolvedPersona,
                AvatarUrl = xmlAvatar ?? existingHint?.AvatarUrl ?? stored?.AvatarUrl,
                PersonaState = targetState,
                CustomStatus = customStatus
            };

            var saved = _storage.UpsertAccount(profile, refreshToken, setActive: true);
            _activeAccount = saved;

            BroadcastGamesPlayedPacket();
            return saved;
        }
        catch
        {
            TearDownActiveCmConnectionLocked();
            throw;
        }
        finally
        {
            _sessionGate.Release();
        }
    }

    private void TearDownActiveCmConnectionLocked()
    {
        _intentionalDisconnect = true;
        _isCmLoggedOn = false;
        _playingSessionBlocked = false;
        try { _pumpCts?.Cancel(); } catch { }
        try
        {
            if (_steamClient is not null && _steamClient.IsConnected)
            {
                _steamUser?.LogOff();
                _steamClient.Disconnect();
            }
        }
        catch { }

        _pumpCts?.Dispose();
        _pumpCts = null;
        _steamClient = null;
        _callbackManager = null;
        _steamUser = null;
        _steamFriends = null;
        _steamApps = null;
        _steamUnified = null;
        _statsHandler = null;
        _ownedLicenses = [];
    }

    private void ScheduleAutoReconnect()
    {
        if (Interlocked.CompareExchange(ref _reconnectInFlight, 1, 0) != 0)
            return;

        _ = Task.Run(async () =>
        {
            try
            {
                var delaysSec = new[] { 3, 6, 12, 20 };
                foreach (var delay in delaysSec)
                {
                    await Task.Delay(TimeSpan.FromSeconds(delay));
                    if (_intentionalDisconnect || _isCmLoggedOn)
                        return;

                    var account = _activeAccount;
                    var user = _lastCmUsername;
                    var token = _lastCmRefreshToken;
                    if (account is null ||
                        account.Mode != AuthModes.SteamKit ||
                        string.IsNullOrWhiteSpace(user) ||
                        string.IsNullOrWhiteSpace(token))
                    {
                        return;
                    }

                    try
                    {
                        await LogOnWithRefreshTokenAsync(user, token, account);
                        return;
                    }
                    catch
                    {
                        // Retry next backoff window
                    }
                }
            }
            finally
            {
                Interlocked.Exchange(ref _reconnectInFlight, 0);
            }
        });
    }

    // =========================================================================
    // 4. PERSONA STATE & UNLIMITED MULTI-GAME IDLING (SMART 32-SLOT ROTATION)
    // =========================================================================

    public AccountProfile? UpdatePresence(string personaState, string? customStatus)
    {
        if (_activeAccount is null)
            return null;

        var normalizedState = PersonaStates.Normalize(personaState);
        var trimmedStatus = string.IsNullOrWhiteSpace(customStatus) ? null : customStatus.Trim();

        _activeAccount.PersonaState = normalizedState;
        _activeAccount.CustomStatus = trimmedStatus;
        _activeAccount = _storage.UpsertAccount(_activeAccount, plainRefreshToken: null, setActive: true);

        if (_isCmLoggedOn && _steamFriends is not null)
        {
            _steamFriends.SetPersonaState(MapToSteamPersonaState(normalizedState));
            BroadcastGamesPlayedPacket();
        }

        return GetActiveAccount();
    }

    public IdlingStatus GetIdlingStatus()
    {
        var (autoIds, autoEnabled) = _storage.GetAutoIdleConfig();
        lock (_idlingLock)
        {
            var allActive = ComputeEffectiveIdlingPoolLocked();
            var (currentBatch, batchIdx, batchTotal) = ComputeCurrentCmBatchLocked(allActive);
            var startedCopy = new Dictionary<int, long>(allActive.Count);
            foreach (var appId in allActive)
            {
                if (_idlingStartedAtMs.TryGetValue(appId, out var ts))
                    startedCopy[appId] = ts;
            }

            return new IdlingStatus
            {
                ActiveAppIds = allActive,
                CurrentBatchAppIds = currentBatch,
                BatchIndex = batchIdx + 1,
                BatchCount = batchTotal,
                NextRotationAtUnixMs = batchTotal > 1 && _nextRotationAtUnixMs > 0 ? _nextRotationAtUnixMs : null,
                IsCmConnected = _isCmLoggedOn,
                StartedAtUnixMs = startedCopy,
                AutoIdleAppIds = autoIds,
                AutoIdleEnabled = autoEnabled
            };
        }
    }

    public IdlingStatus ToggleIdlingApp(int appId)
    {
        if (appId <= 0)
            return GetIdlingStatus();

        EnsureIdlingCapableSessionOrThrow();

        var added = false;
        lock (_idlingLock)
        {
            if (!_manualIdlingApps.Remove(appId))
            {
                _manualIdlingApps.Add(appId);
                added = true;
            }
            SyncTimestampsAndBroadcastLocked(claimSessionIfBlocked: added);
        }

        return GetIdlingStatus();
    }

    public IdlingStatus SetIdlingApps(IEnumerable<int> appIds)
    {
        var cleanList = appIds.Where(id => id > 0).Distinct().ToList();
        if (cleanList.Count > 0)
        {
            EnsureIdlingCapableSessionOrThrow();
        }

        lock (_idlingLock)
        {
            _manualIdlingApps.Clear();
            _manualIdlingApps.AddRange(cleanList);
            _batchRotationIndex = 0;
            _nextRotationAtUnixMs = cleanList.Count > MaxSteamConcurrentSlots
                ? DateTimeOffset.UtcNow.Add(BatchRotationInterval).ToUnixTimeMilliseconds()
                : 0;
            SyncTimestampsAndBroadcastLocked(claimSessionIfBlocked: cleanList.Count > 0);
        }

        return GetIdlingStatus();
    }

    public IdlingStatus RotateIdlingBatchNow()
    {
        lock (_idlingLock)
        {
            var allActive = ComputeEffectiveIdlingPoolLocked();
            var (_, _, batchTotal) = ComputeCurrentCmBatchLocked(allActive);
            if (batchTotal > 1)
            {
                _batchRotationIndex = (_batchRotationIndex + 1) % batchTotal;
                _nextRotationAtUnixMs = DateTimeOffset.UtcNow.Add(BatchRotationInterval).ToUnixTimeMilliseconds();
            }
            SyncTimestampsAndBroadcastLocked(claimSessionIfBlocked: allActive.Count > 0);
        }

        return GetIdlingStatus();
    }

    public IdlingStatus StopAllIdling()
    {
        lock (_idlingLock)
        {
            _manualIdlingApps.Clear();
            _batchRotationIndex = 0;
            _nextRotationAtUnixMs = 0;
            SyncTimestampsAndBroadcastLocked(claimSessionIfBlocked: false);
        }

        return GetIdlingStatus();
    }

    public IdlingStatus SetAutoIdleList(IEnumerable<int> appIds, bool enabled)
    {
        _storage.SetAutoIdleConfig(appIds, enabled);
        return GetIdlingStatus();
    }

    public void SetOverlayIdlingApps(string source, IEnumerable<int> appIds)
    {
        lock (_idlingLock)
        {
            var target = source == "unlocker" ? _unlockerOverlayApps : _farmerOverlayApps;
            target.Clear();
            target.AddRange(appIds.Where(id => id > 0).Distinct().Take(MaxSteamConcurrentSlots));
            SyncTimestampsAndBroadcastLocked(claimSessionIfBlocked: target.Count > 0);
        }
    }

    private void EnsureIdlingCapableSessionOrThrow()
    {
        var account = _activeAccount ?? throw new InvalidOperationException("Chưa đăng nhập tài khoản Steam.");

        if (account.Mode == AuthModes.Local)
        {
            // Check if a saved SteamKit CM refresh token exists for the same SteamID so we can upgrade automatically!
            var cmRecord = _storage.GetStoredAccount($"{AuthModes.SteamKit}:{account.SteamId}");
            var token = cmRecord is not null ? _storage.DecryptRefreshToken(cmRecord) : null;
            if (cmRecord is not null && !string.IsNullOrWhiteSpace(token))
            {
                LogOnWithRefreshTokenAsync(cmRecord.Username, token, cmRecord.ToProfile()).GetAwaiter().GetResult();
                return;
            }

            throw new InvalidOperationException(
                "Chế độ 'Steam trên máy' chỉ dùng để xem thư viện/SAM cục bộ. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để treo giờ chơi thật trên máy chủ Valve!");
        }

        if (!_isCmLoggedOn && !string.IsNullOrWhiteSpace(_lastCmUsername) && !string.IsNullOrWhiteSpace(_lastCmRefreshToken))
        {
            ScheduleAutoReconnect();
        }
    }

    private void TickIdlingRotationAndHeartbeat()
    {
        List<int> batchToSend;
        lock (_idlingLock)
        {
            var allActive = ComputeEffectiveIdlingPoolLocked();
            if (allActive.Count == 0)
                return;

            var (_, _, batchTotal) = ComputeCurrentCmBatchLocked(allActive);
            var nowMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            if (batchTotal > 1)
            {
                if (_nextRotationAtUnixMs <= 0)
                {
                    _nextRotationAtUnixMs = nowMs + (long)BatchRotationInterval.TotalMilliseconds;
                }
                else if (nowMs >= _nextRotationAtUnixMs)
                {
                    _batchRotationIndex = (_batchRotationIndex + 1) % batchTotal;
                    _nextRotationAtUnixMs = nowMs + (long)BatchRotationInterval.TotalMilliseconds;
                }
            }

            (batchToSend, _, _) = ComputeCurrentCmBatchLocked(allActive);
        }

        if (!_playingSessionBlocked)
        {
            BroadcastGamesPlayedPacket(batchToSend, claimSessionIfBlocked: false);
        }
    }

    private void ClearAllIdlingInternal()
    {
        lock (_idlingLock)
        {
            _manualIdlingApps.Clear();
            _unlockerOverlayApps.Clear();
            _farmerOverlayApps.Clear();
            _idlingStartedAtMs.Clear();
            _batchRotationIndex = 0;
            _nextRotationAtUnixMs = 0;
            BroadcastGamesPlayedPacket([]);
        }
    }

    private List<int> ComputeEffectiveIdlingPoolLocked() =>
        _unlockerOverlayApps
            .Concat(_farmerOverlayApps)
            .Concat(_manualIdlingApps)
            .Distinct()
            .ToList();

    private (List<int> CurrentBatch, int BatchIdx, int BatchTotal) ComputeCurrentCmBatchLocked(List<int> allActive)
    {
        if (allActive.Count <= MaxSteamConcurrentSlots)
            return (allActive, 0, 1);

        var pinned = _unlockerOverlayApps
            .Concat(_farmerOverlayApps)
            .Distinct()
            .Take(16)
            .ToList();
        var pinnedSet = pinned.ToHashSet();

        var rotatable = allActive.Where(id => !pinnedSet.Contains(id)).ToList();
        var slotsPerBatch = Math.Max(1, MaxSteamConcurrentSlots - pinned.Count);
        var batchTotal = Math.Max(1, (int)Math.Ceiling(rotatable.Count / (double)slotsPerBatch));
        var safeIdx = ((_batchRotationIndex % batchTotal) + batchTotal) % batchTotal;

        var slice = rotatable
            .Skip(safeIdx * slotsPerBatch)
            .Take(slotsPerBatch);

        var batch = pinned.Concat(slice).Take(MaxSteamConcurrentSlots).ToList();
        return (batch, safeIdx, batchTotal);
    }

    private void SyncTimestampsAndBroadcastLocked(bool claimSessionIfBlocked = false)
    {
        var allActive = ComputeEffectiveIdlingPoolLocked();
        var nowMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var activeSet = allActive.ToHashSet();

        foreach (var key in _idlingStartedAtMs.Keys.Where(k => !activeSet.Contains(k)).ToList())
        {
            _idlingStartedAtMs.Remove(key);
        }

        foreach (var appId in allActive)
        {
            _idlingStartedAtMs.TryAdd(appId, nowMs);
        }

        if (allActive.Count > MaxSteamConcurrentSlots && _nextRotationAtUnixMs <= 0)
        {
            _nextRotationAtUnixMs = nowMs + (long)BatchRotationInterval.TotalMilliseconds;
        }
        else if (allActive.Count <= MaxSteamConcurrentSlots)
        {
            _batchRotationIndex = 0;
            _nextRotationAtUnixMs = 0;
        }

        var (currentBatch, _, _) = ComputeCurrentCmBatchLocked(allActive);
        BroadcastGamesPlayedPacket(currentBatch, claimSessionIfBlocked);
    }

    private void BroadcastGamesPlayedPacket(List<int>? precomputedBatch = null, bool claimSessionIfBlocked = false)
    {
        if (!_isCmLoggedOn || _steamClient is null || !_steamClient.IsConnected)
            return;

        List<int> apps;
        lock (_idlingLock)
        {
            if (precomputedBatch is not null)
            {
                apps = precomputedBatch.Take(MaxSteamConcurrentSlots).ToList();
            }
            else
            {
                var all = ComputeEffectiveIdlingPoolLocked();
                (apps, _, _) = ComputeCurrentCmBatchLocked(all);
            }
        }

        // If another logged-in Steam Client holds a stale playing session lock and the user explicitly requested idling,
        // kick the stale playing lock so Valve CM immediately accepts our CMsgClientGamesPlayed packet!
        if (apps.Count > 0 && claimSessionIfBlocked && _playingSessionBlocked)
        {
            try
            {
                var kickMsg = new ClientMsgProtobuf<CMsgClientKickPlayingSession>(EMsg.ClientKickPlayingSession);
                kickMsg.Body.only_stop_game = false;
                _steamClient.Send(kickMsg);
                _playingSessionBlocked = false;
            }
            catch
            {
                // Non-fatal
            }
        }

        // Ensure Free-to-Play / Free-on-Demand licenses are claimed on this account so Valve CM doesn't drop unactivated F2P AppIDs
        if (apps.Count > 0)
        {
            EnsureFreeLicensesForBatch(apps);
        }

        var msg = new ClientMsgProtobuf<CMsgClientGamesPlayed>(EMsg.ClientGamesPlayed);
        msg.Body.client_os_type = (uint)EOSType.Windows10;
        var customStatus = _activeAccount?.CustomStatus;

        if (apps.Count == 0)
        {
            if (!string.IsNullOrWhiteSpace(customStatus))
            {
                msg.Body.games_played.Add(new CMsgClientGamesPlayed.GamePlayed
                {
                    game_id = new GameID { AppType = GameID.GameType.Shortcut, ModID = uint.MaxValue }.ToUInt64(),
                    game_extra_info = customStatus
                });
            }
        }
        else
        {
            for (var i = 0; i < apps.Count; i++)
            {
                var entry = new CMsgClientGamesPlayed.GamePlayed
                {
                    game_id = new GameID((uint)apps[i]).ToUInt64()
                };

                if (i == 0 && !string.IsNullOrWhiteSpace(customStatus))
                {
                    entry.game_extra_info = customStatus;
                }

                msg.Body.games_played.Add(entry);
            }
        }

        try
        {
            _steamClient.Send(msg);
        }
        catch
        {
            // Ignore transient socket drop
        }
    }

    private void EnsureFreeLicensesForBatch(List<int> batchApps)
    {
        var appsHandler = _steamApps;
        if (appsHandler is null || !_isCmLoggedOn)
            return;

        var candidates = batchApps
            .Where(id => id > 0 && !_licensedAppIds.ContainsKey(id) && _requestedFreeLicenseApps.TryAdd(id, 1))
            .Select(id => (uint)id)
            .ToList();

        if (candidates.Count == 0)
            return;

        _ = Task.Run(async () =>
        {
            try
            {
                using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(8));
                var jobTask = appsHandler.RequestFreeLicense(candidates).ToTask();
                var completed = await Task.WhenAny(jobTask, Task.Delay(Timeout.Infinite, cts.Token));
                if (completed != jobTask)
                    return;

                var cb = await jobTask;
                if (cb.Result == EResult.OK && cb.GrantedApps.Count > 0)
                {
                    foreach (var granted in cb.GrantedApps)
                        _licensedAppIds[(int)granted] = 1;

                    // Re-broadcast so newly granted Free-to-Play apps immediately register as In-Game on Steam CM!
                    BroadcastGamesPlayedPacket();
                }
            }
            catch
            {
                // Ignore if already owned or paid app
            }
        });
    }

    // =========================================================================
    // 5. OWNED GAMES LIBRARY (PICS + WEB API / COMMUNITY XML + LOCAL ACF)
    // =========================================================================

    public string GetKnownGameName(int appId)
    {
        var steamId = _activeAccount?.SteamId;
        if (!string.IsNullOrWhiteSpace(steamId) && _memoryGamesCache.TryGetValue(steamId, out var list))
        {
            var hit = list.FirstOrDefault(g => g.AppId == appId);
            if (hit is not null && !string.IsNullOrWhiteSpace(hit.Name))
                return hit.Name;
        }
        return $"App {appId}";
    }

    public async Task<List<GameItem>> GetGamesLibraryAsync(bool refresh)
    {
        var account = _activeAccount;
        if (account is null)
            return [];

        if (!refresh)
        {
            if (_memoryGamesCache.TryGetValue(account.SteamId, out var memCached) && memCached.Count > 0)
                return memCached;

            var diskCached = _storage.LoadCachedGames(account.SteamId);
            if (diskCached is not null && diskCached.Count > 0)
            {
                var missingArt = diskCached.Any(g => string.IsNullOrWhiteSpace(g.CoverUrl) || string.IsNullOrWhiteSpace(g.HeaderUrl));
                var missingPlaytime = _isCmLoggedOn && diskCached.All(g => g.PlaytimeMinutes == 0);

                if (missingPlaytime)
                {
                    var cmOwned = await TryFetchOwnedGamesViaUnifiedPlayerAsync(account.SteamId);
                    if (cmOwned.Count > 0)
                    {
                        var byId = diskCached.ToDictionary(g => g.AppId);
                        foreach (var cg in cmOwned)
                        {
                            if (byId.TryGetValue(cg.AppId, out var ex))
                            {
                                ex.PlaytimeMinutes = Math.Max(ex.PlaytimeMinutes, cg.PlaytimeMinutes);
                                ex.LastPlayedUnix = Math.Max(ex.LastPlayedUnix, cg.LastPlayedUnix);
                                if (!string.IsNullOrWhiteSpace(cg.Name) &&
                                    (string.IsNullOrWhiteSpace(ex.Name) || ex.Name.StartsWith("App ", StringComparison.Ordinal)))
                                {
                                    ex.Name = cg.Name;
                                }
                            }
                            else
                            {
                                byId[cg.AppId] = cg;
                            }
                        }

                        diskCached = byId.Values
                            .OrderByDescending(g => g.PlaytimeMinutes)
                            .ThenBy(g => g.Name, StringComparer.OrdinalIgnoreCase)
                            .ToList();
                    }
                }

                if (missingArt || missingPlaytime)
                {
                    await _artwork.EnrichGamesAsync(diskCached);
                    _storage.SaveCachedGames(account.SteamId, diskCached);
                }

                _memoryGamesCache[account.SteamId] = diskCached;
                return diskCached;
            }
        }

        var prefs = _storage.GetPreferences();
        var merged = new Dictionary<int, GameItem>();

        // 0. Authenticated SteamKit2 Unified Player.GetOwnedGames#1 (works on 100% private profiles without API key!)
        if (account.Mode == AuthModes.SteamKit && _isCmLoggedOn)
        {
            var unifiedGames = await TryFetchOwnedGamesViaUnifiedPlayerAsync(account.SteamId);
            foreach (var ug in unifiedGames)
            {
                merged[ug.AppId] = ug;
                _licensedAppIds[ug.AppId] = 1;
            }
        }

        // 1. Remote Web API or Community XML (fallback / supplement)
        var remoteGames = await _localSteam.FetchRemoteOwnedGamesAsync(account.SteamId, prefs.SteamWebApiKey);
        foreach (var g in remoteGames)
        {
            if (merged.TryGetValue(g.AppId, out var ex))
            {
                ex.PlaytimeMinutes = Math.Max(ex.PlaytimeMinutes, g.PlaytimeMinutes);
                ex.LastPlayedUnix = Math.Max(ex.LastPlayedUnix, g.LastPlayedUnix);
            }
            else
            {
                merged[g.AppId] = g;
            }
        }

        // 2. Local installed appmanifest_*.acf
        foreach (var local in _localSteam.ScanInstalledGames())
        {
            if (merged.TryGetValue(local.AppId, out var existing))
            {
                if (local.LastPlayedUnix > existing.LastPlayedUnix)
                    existing.LastPlayedUnix = local.LastPlayedUnix;
                if (string.IsNullOrWhiteSpace(existing.Name) || existing.Name.StartsWith("App ", StringComparison.Ordinal))
                    existing.Name = local.Name;
            }
            else
            {
                merged[local.AppId] = local;
            }
        }

        // 3. SteamKit PICS active (non-expired) licenses -> PICSGetProductInfo
        if (account.Mode == AuthModes.SteamKit && _isCmLoggedOn && _steamApps is not null)
        {
            var picsGames = await FetchOwnedGamesViaPicsAsync(merged.Keys.ToHashSet());
            foreach (var pg in picsGames)
            {
                if (!merged.ContainsKey(pg.AppId))
                    merged[pg.AppId] = pg;
            }
        }

        // 4. Local binary stats achievement counts where cached on disk
        _localSteam.EnrichGamesWithLocalAchievementCounts(account.SteamId, merged.Values);

        var finalGames = merged.Values
            .OrderByDescending(g => g.PlaytimeMinutes)
            .ThenBy(g => g.Name, StringComparer.OrdinalIgnoreCase)
            .ToList();

        // 5. Resolve 4-tier cover/header/hero artwork URLs (handles 2024-2026 SHA-1 hashed Store assets & Test Servers)
        await _artwork.EnrichGamesAsync(finalGames);

        _memoryGamesCache[account.SteamId] = finalGames;
        _storage.SaveCachedGames(account.SteamId, finalGames);
        return finalGames;
    }

    private async Task<List<GameItem>> TryFetchOwnedGamesViaUnifiedPlayerAsync(string steamId)
    {
        var list = new List<GameItem>();
        var unified = _steamUnified;
        if (unified is null || !_isCmLoggedOn || !ulong.TryParse(steamId, out var steamId64))
            return list;

        try
        {
            var playerService = unified.CreateService<Player>();
            var req = new CPlayer_GetOwnedGames_Request
            {
                steamid = steamId64,
                include_appinfo = true,
                include_played_free_games = true,
                include_free_sub = false
            };

            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(12));
            var jobTask = playerService.GetOwnedGames(req).ToTask();
            var completed = await Task.WhenAny(jobTask, Task.Delay(Timeout.Infinite, cts.Token));
            if (completed != jobTask)
                return list;

            var resp = await jobTask;
            if (resp.Result != EResult.OK || resp.Body?.games is null)
                return list;

            foreach (var g in resp.Body.games)
            {
                var appId = (int)g.appid;
                if (appId <= 0 || appId is 228980 or 250820)
                    continue;

                list.Add(new GameItem
                {
                    AppId = appId,
                    Name = string.IsNullOrWhiteSpace(g.name) ? $"App {appId}" : g.name,
                    PlaytimeMinutes = g.playtime_forever,
                    LastPlayedUnix = g.rtime_last_played
                });
            }
        }
        catch
        {
            // Non-fatal fallback to PICS/XML
        }

        return list;
    }

    private async Task<List<GameItem>> FetchOwnedGamesViaPicsAsync(HashSet<int> alreadyKnownAppIds)
    {
        var discovered = new List<GameItem>();
        var appsHandler = _steamApps;
        if (appsHandler is null || !_isCmLoggedOn)
            return discovered;

        // Wait up to 2.5s if LicenseListCallback hasn't arrived yet right after login
        for (var i = 0; i < 25 && _ownedLicenses.Count == 0 && _isCmLoggedOn; i++)
        {
            await Task.Delay(100);
        }

        // Exclude expired free-weekend / subscription licenses so unplayable expired packages don't pollute idling
        var licenses = _ownedLicenses
            .Where(l => l.PackageID != 0 && (l.LicenseFlags & ELicenseFlags.Expired) == 0)
            .ToList();
        if (licenses.Count == 0)
            return discovered;

        var ownedAppIds = new HashSet<uint>();
        try
        {
            foreach (var chunk in licenses.Chunk(150))
            {
                var pkgReqs = chunk.Select(l => new SteamApps.PICSRequest(l.PackageID, l.AccessToken));
                using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(12));
                var jobTask = appsHandler.PICSGetProductInfo([], pkgReqs).ToTask();
                var finished = await Task.WhenAny(jobTask, Task.Delay(Timeout.Infinite, cts.Token));
                if (finished != jobTask)
                    break;

                var resultSet = await jobTask;
                if (resultSet.Results is null)
                    continue;

                foreach (var cb in resultSet.Results)
                {
                    foreach (var (_, pkgInfo) in cb.Packages)
                    {
                        var appIdsNode = pkgInfo.KeyValues["appids"];
                        if (appIdsNode == KeyValue.Invalid)
                            continue;

                        foreach (var child in appIdsNode.Children)
                        {
                            var val = child.AsUnsignedInteger(0);
                            if (val > 0)
                            {
                                _licensedAppIds[(int)val] = 1;
                                if (!alreadyKnownAppIds.Contains((int)val))
                                    ownedAppIds.Add(val);
                            }
                        }
                    }
                }
            }

            foreach (var appChunk in ownedAppIds.Take(2500).Chunk(140))
            {
                var appReqs = appChunk.Select(id => new SteamApps.PICSRequest(id));
                using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(12));
                var jobTask = appsHandler.PICSGetProductInfo(appReqs, []).ToTask();
                var finished = await Task.WhenAny(jobTask, Task.Delay(Timeout.Infinite, cts.Token));
                if (finished != jobTask)
                    break;

                var resultSet = await jobTask;
                if (resultSet.Results is null)
                    continue;

                foreach (var cb in resultSet.Results)
                {
                    foreach (var (appId, appInfo) in cb.Apps)
                    {
                        var common = appInfo.KeyValues["common"];
                        if (common == KeyValue.Invalid)
                            continue;

                        _artwork.IngestPicsCommon((int)appId, common);

                        var appType = common["type"].AsString() ?? string.Empty;
                        if (!string.Equals(appType, "game", StringComparison.OrdinalIgnoreCase))
                            continue;

                        var name = common["name"].AsString();
                        if (string.IsNullOrWhiteSpace(name))
                            continue;

                        discovered.Add(new GameItem
                        {
                            AppId = (int)appId,
                            Name = name,
                            PlaytimeMinutes = 0,
                            LastPlayedUnix = 0
                        });
                    }
                }
            }
        }
        catch
        {
            // Non-fatal PICS timeout
        }

        return discovered;
    }

    // =========================================================================
    // 6. REAL SAM — ACHIEVEMENTS & STATS READER / WRITER + FREE LICENSE CLAIM
    // =========================================================================

    public async Task<(bool Granted, string Message)> ClaimFreeLicenseAsync(int appId, int? parentAppId = null)
    {
        if (appId <= 0)
            return (false, "AppID không hợp lệ.");

        var account = _activeAccount;
        if (account is null)
            return (false, "Vui lòng đăng nhập tài khoản Steam trước khi nhận game miễn phí.");

        if (account.Mode == AuthModes.Local)
        {
            var cmRec = _storage.GetStoredAccount($"{AuthModes.SteamKit}:{account.SteamId}");
            var tok = cmRec is not null ? _storage.DecryptRefreshToken(cmRec) : null;
            if (cmRec is not null && !string.IsNullOrWhiteSpace(tok))
            {
                await LogOnWithRefreshTokenAsync(cmRec.Username, tok, cmRec.ToProfile());
            }
        }

        if (!_isCmLoggedOn || _steamApps is null)
        {
            return (false, "Cần đăng nhập qua Quét mã QR hoặc Tài khoản Steam để nhận trực tiếp giấy phép vào tài khoản.");
        }

        var toRequest = new List<uint>();
        if (parentAppId is > 0 && parentAppId.Value != appId)
            toRequest.Add((uint)parentAppId.Value);
        toRequest.Add((uint)appId);

        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var jobTask = _steamApps.RequestFreeLicense(toRequest).ToTask();
            var finished = await Task.WhenAny(jobTask, Task.Delay(Timeout.Infinite, cts.Token));
            if (finished != jobTask)
                return (false, "Quá thời gian chờ phản hồi từ máy chủ Steam CM.");

            var cb = await jobTask;
            if (cb.Result == EResult.OK)
            {
                foreach (var g in cb.GrantedApps)
                    _licensedAppIds[(int)g] = 1;

                if (cb.GrantedApps.Contains((uint)appId) || cb.GrantedPackages.Count > 0)
                {
                    // Clear memory cache so newly claimed game shows up on next library sync
                    _memoryGamesCache.TryRemove(_activeAccount!.SteamId, out _);
                    return (true, "Đã kích hoạt giấy phép miễn phí trực tiếp vào tài khoản Steam của bạn!");
                }

                if (_licensedAppIds.ContainsKey(appId))
                {
                    return (true, "Trò chơi / Gói nội dung này đã có sẵn trong tài khoản Steam của bạn.");
                }
            }

            return (false, "Gói khuyến mãi 100% này yêu cầu xác nhận giỏ hàng 0₫ trên Steam Store — đang mở trang nhận game...");
        }
        catch (Exception ex)
        {
            return (false, ex.Message);
        }
    }

    public async Task<GameSamData> GetSamDataAsync(int appId)
    {
        var account = _activeAccount ?? throw new InvalidOperationException("Chưa đăng nhập tài khoản Steam.");
        var prefs = _storage.GetPreferences();
        var fallbackName = GetKnownGameName(appId);

        // If user is in Local Mode and has a stored SteamKit CM session for the same SteamID, upgrade to real CM automatically!
        if (account.Mode == AuthModes.Local)
        {
            var cmRecord = _storage.GetStoredAccount($"{AuthModes.SteamKit}:{account.SteamId}");
            var token = cmRecord is not null ? _storage.DecryptRefreshToken(cmRecord) : null;
            if (cmRecord is not null && !string.IsNullOrWhiteSpace(token))
            {
                try
                {
                    account = await LogOnWithRefreshTokenAsync(cmRecord.Username, token, cmRecord.ToProfile());
                }
                catch
                {
                    // Fallback to local disk schema if offline
                }
            }
        }

        if (account.Mode == AuthModes.SteamKit && _isCmLoggedOn)
        {
            var cmData = await TryFetchCmSamDataAsync(account.SteamId, appId, fallbackName, prefs.Language);
            if (cmData is not null)
            {
                UpdateCachedGameAchievementCounts(account.SteamId, appId, cmData);
                return cmData;
            }
        }

        var localData = await _localSteam.TryLoadLocalSamDataAsync(
            account.SteamId,
            appId,
            fallbackName,
            prefs.Language,
            prefs.SteamWebApiKey);

        if (localData is not null)
        {
            UpdateCachedGameAchievementCounts(account.SteamId, appId, localData);
            return localData;
        }

        return new GameSamData
        {
            AppId = appId,
            GameName = fallbackName,
            Achievements = [],
            Stats = [],
            Source = account.Mode == AuthModes.SteamKit ? "steamkit_cm" : "local_schema"
        };
    }

    public async Task<GameSamData> UpdateSamAchievementsAsync(
        int appId,
        IReadOnlyCollection<string> unlockIds,
        IReadOnlyCollection<string> lockIds)
    {
        var account = _activeAccount ?? throw new InvalidOperationException("Chưa đăng nhập tài khoản Steam.");
        var prefs = _storage.GetPreferences();
        var fallbackName = GetKnownGameName(appId);

        if (account.Mode == AuthModes.Local)
        {
            var cmRecord = _storage.GetStoredAccount($"{AuthModes.SteamKit}:{account.SteamId}");
            var token = cmRecord is not null ? _storage.DecryptRefreshToken(cmRecord) : null;
            if (cmRecord is not null && !string.IsNullOrWhiteSpace(token))
            {
                account = await LogOnWithRefreshTokenAsync(cmRecord.Username, token, cmRecord.ToProfile());
            }
            else
            {
                throw new InvalidOperationException(
                    "Chế độ 'Steam trên máy' chỉ cho phép xem thử. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để ghi thành tựu thật lên máy chủ Valve!");
            }
        }

        if (!_isCmLoggedOn)
        {
            throw new InvalidOperationException("Đang kết nối lại máy chủ Steam CM, vui lòng thử lại sau vài giây.");
        }

        await _samGate.WaitAsync();
        try
        {
            return await WithTemporarySamGameSessionAsync(appId, async () =>
            {
                if (!_cmSamCache.TryGetValue((account.SteamId, appId), out var state))
                {
                    await TryFetchCmSamDataInternalAsync(account.SteamId, appId, fallbackName, prefs.Language);
                    _cmSamCache.TryGetValue((account.SteamId, appId), out state);
                }

                if (state is null)
                    throw new InvalidOperationException("Máy chủ Steam CM không trả về schema thành tựu cho trò chơi này (hãy kiểm tra bạn đang sở hữu bản quyền game còn hiệu lực).");

                var unlockSet = new HashSet<string>(unlockIds, StringComparer.OrdinalIgnoreCase);
                var lockSet = new HashSet<string>(lockIds, StringComparer.OrdinalIgnoreCase);
                var modifiedBlocks = ComputeModifiedAchievementBlocks(state, unlockSet, lockSet);

                if (modifiedBlocks.Count > 0)
                {
                    var storeResp = await SendStoreUserStats2CoreAsync(account.SteamId, appId, state.CrcStats, modifiedBlocks);

                    // If CRC was out-of-date on Valve's UGS server, refresh CRC and retry once automatically!
                    if (((EResult)storeResp.eresult != EResult.OK || storeResp.stats_out_of_date) &&
                        await TryFetchCmSamDataInternalAsync(account.SteamId, appId, fallbackName, prefs.Language) is not null &&
                        _cmSamCache.TryGetValue((account.SteamId, appId), out var refreshedState))
                    {
                        state = refreshedState;
                        modifiedBlocks = ComputeModifiedAchievementBlocks(state, unlockSet, lockSet);
                        if (modifiedBlocks.Count > 0)
                        {
                            storeResp = await SendStoreUserStats2CoreAsync(account.SteamId, appId, state.CrcStats, modifiedBlocks);
                        }
                    }

                    var eresult = (EResult)storeResp.eresult;
                    if (eresult != EResult.OK)
                    {
                        throw new InvalidOperationException(
                            $"Steam CM từ chối lưu thay đổi ({eresult}). Một số thành tựu có thể được bảo vệ phía máy chủ (Server-Side).");
                    }

                    state.CrcStats = storeResp.crc_stats;
                    var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
                    foreach (var (uStatId, mask) in modifiedBlocks)
                    {
                        state.RawStats[uStatId] = mask;
                        for (var b = 0; b < 32; b++)
                        {
                            var isSet = (mask & (1u << b)) != 0;
                            if (isSet)
                            {
                                if (!state.UnlockTimes.TryGetValue((uStatId, b), out var prevTs) || prevTs <= 0)
                                    state.UnlockTimes[(uStatId, b)] = nowSec;
                            }
                            else
                            {
                                state.UnlockTimes.Remove((uStatId, b));
                            }
                        }
                    }
                }

                var refreshed = await TryFetchCmSamDataInternalAsync(account.SteamId, appId, fallbackName, prefs.Language);
                if (refreshed is not null)
                {
                    UpdateCachedGameAchievementCounts(account.SteamId, appId, refreshed);
                    return refreshed;
                }

                var composed = await _samParser.ComposeSamDataAsync(
                    appId, fallbackName, "steamkit_cm", state.Schema, state.RawStats, state.UnlockTimes);
                UpdateCachedGameAchievementCounts(account.SteamId, appId, composed);
                return composed;
            });
        }
        finally
        {
            _samGate.Release();
        }
    }

    private static Dictionary<uint, uint> ComputeModifiedAchievementBlocks(
        CachedSamSessionState state,
        HashSet<string> unlockSet,
        HashSet<string> lockSet)
    {
        var modifiedBlocks = new Dictionary<uint, uint>();
        foreach (var group in state.Schema.Achievements.GroupBy(a => a.StatId))
        {
            var uStatId = unchecked((uint)group.Key);
            var currentMask = state.RawStats.GetValueOrDefault(uStatId, 0u);
            foreach (var def in group)
            {
                if (state.UnlockTimes.TryGetValue((uStatId, def.BitIndex), out var ts) && ts > 0)
                    currentMask |= 1u << def.BitIndex;
            }

            var newMask = currentMask;
            foreach (var def in group)
            {
                if (def.ProtectedByServer)
                    continue;

                if (unlockSet.Contains(def.Id))
                    newMask |= 1u << def.BitIndex;
                else if (lockSet.Contains(def.Id))
                    newMask &= ~(1u << def.BitIndex);
            }

            if (newMask != currentMask)
            {
                modifiedBlocks[uStatId] = newMask;
            }
        }
        return modifiedBlocks;
    }

    public async Task<GameSamData> UpdateSamStatsAsync(
        int appId,
        IReadOnlyCollection<SamStatMutation> updates)
    {
        var account = _activeAccount ?? throw new InvalidOperationException("Chưa đăng nhập tài khoản Steam.");
        var prefs = _storage.GetPreferences();
        var fallbackName = GetKnownGameName(appId);

        if (account.Mode == AuthModes.Local)
        {
            var cmRecord = _storage.GetStoredAccount($"{AuthModes.SteamKit}:{account.SteamId}");
            var token = cmRecord is not null ? _storage.DecryptRefreshToken(cmRecord) : null;
            if (cmRecord is not null && !string.IsNullOrWhiteSpace(token))
            {
                account = await LogOnWithRefreshTokenAsync(cmRecord.Username, token, cmRecord.ToProfile());
            }
            else
            {
                throw new InvalidOperationException(
                    "Chế độ 'Steam trên máy' chỉ cho phép xem thử. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để lưu chỉ số thống kê thật lên máy chủ Valve!");
            }
        }

        if (!_isCmLoggedOn)
        {
            throw new InvalidOperationException("Đang kết nối lại máy chủ Steam CM, vui lòng thử lại sau vài giây.");
        }

        await _samGate.WaitAsync();
        try
        {
            return await WithTemporarySamGameSessionAsync(appId, async () =>
            {
                if (!_cmSamCache.TryGetValue((account.SteamId, appId), out var state))
                {
                    await TryFetchCmSamDataInternalAsync(account.SteamId, appId, fallbackName, prefs.Language);
                    _cmSamCache.TryGetValue((account.SteamId, appId), out state);
                }

                if (state is null)
                    throw new InvalidOperationException("Máy chủ Steam CM không trả về schema chỉ số cho trò chơi này.");

                var modifiedStats = new Dictionary<uint, uint>();
                foreach (var mut in updates)
                {
                    var def = state.Schema.Stats.FirstOrDefault(s =>
                        string.Equals(s.Id, mut.Id, StringComparison.OrdinalIgnoreCase));
                    if (def is null || def.ProtectedByServer)
                        continue;

                    var uStatId = unchecked((uint)def.StatNum);
                    var encoded = def.Kind == "float"
                        ? BitConverter.SingleToUInt32Bits((float)mut.Value)
                        : unchecked((uint)(int)Math.Round(mut.Value));

                    modifiedStats[uStatId] = encoded;
                }

                if (modifiedStats.Count > 0)
                {
                    var storeResp = await SendStoreUserStats2CoreAsync(account.SteamId, appId, state.CrcStats, modifiedStats);
                    if ((EResult)storeResp.eresult != EResult.OK)
                    {
                        throw new InvalidOperationException($"Steam CM từ chối lưu chỉ số ({(EResult)storeResp.eresult}).");
                    }

                    state.CrcStats = storeResp.crc_stats;
                    foreach (var (uStatId, val) in modifiedStats)
                        state.RawStats[uStatId] = val;
                }

                var refreshed = await TryFetchCmSamDataInternalAsync(account.SteamId, appId, fallbackName, prefs.Language);
                if (refreshed is not null)
                    return refreshed;

                return await _samParser.ComposeSamDataAsync(
                    appId, fallbackName, "steamkit_cm", state.Schema, state.RawStats, state.UnlockTimes);
            });
        }
        finally
        {
            _samGate.Release();
        }
    }

    private async Task<GameSamData?> TryFetchCmSamDataAsync(
        string steamId,
        int appId,
        string fallbackGameName,
        string language)
    {
        await _samGate.WaitAsync();
        try
        {
            return await WithTemporarySamGameSessionAsync(appId, () =>
                TryFetchCmSamDataInternalAsync(steamId, appId, fallbackGameName, language));
        }
        finally
        {
            _samGate.Release();
        }
    }

    private async Task<T> WithTemporarySamGameSessionAsync<T>(int appId, Func<Task<T>> action)
    {
        // 1. Activate Free-to-Play license if missing so UGS accepts GetUserStats / StoreUserStats2
        if (_isCmLoggedOn && _steamApps is not null && !_licensedAppIds.ContainsKey(appId) && _requestedFreeLicenseApps.TryAdd(appId, 1))
        {
            try
            {
                using var licCts = new CancellationTokenSource(TimeSpan.FromSeconds(2.5));
                var licTask = _steamApps.RequestFreeLicense([(uint)appId]).ToTask();
                if (await Task.WhenAny(licTask, Task.Delay(Timeout.Infinite, licCts.Token)) == licTask)
                {
                    var cb = await licTask;
                    if (cb.Result == EResult.OK)
                    {
                        foreach (var g in cb.GrantedApps)
                            _licensedAppIds[(int)g] = 1;
                    }
                }
            }
            catch
            {
                // Ignore
            }
        }

        // 2. Ensure target game is active in ClientGamesPlayed during SAM UGS operations
        var temporarilyAdded = false;
        lock (_idlingLock)
        {
            var allBefore = ComputeEffectiveIdlingPoolLocked();
            var (activeBatchBefore, _, _) = ComputeCurrentCmBatchLocked(allBefore);
            if (!activeBatchBefore.Contains(appId))
            {
                temporarilyAdded = true;
                var withTarget = new List<int> { appId };
                withTarget.AddRange(activeBatchBefore.Take(MaxSteamConcurrentSlots - 1));
                BroadcastGamesPlayedPacket(withTarget, claimSessionIfBlocked: true);
            }
        }

        try
        {
            if (temporarilyAdded)
                await Task.Delay(220);

            return await action();
        }
        finally
        {
            if (temporarilyAdded)
            {
                BroadcastGamesPlayedPacket();
            }
        }
    }

    private async Task<GameSamData?> TryFetchCmSamDataInternalAsync(
        string steamId,
        int appId,
        string fallbackGameName,
        string language)
    {
        if (!_isCmLoggedOn || _steamClient is null || _statsHandler is null)
            return null;

        if (!ulong.TryParse(steamId, out var steamId64))
            return null;

        var gameId = new GameID((uint)appId).ToUInt64();
        CMsgClientGetUserStatsResponse? resp = null;

        // Up to 2 attempts in case UGS is still warming up the game session after ClientGamesPlayed
        for (var attempt = 0; attempt < 2; attempt++)
        {
            var jobId = _steamClient.GetNextJobID();
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var waitTask = _statsHandler.WaitGetStatsAsync(jobId.Value, gameId, cts.Token);

            var req = new ClientMsgProtobuf<CMsgClientGetUserStats>(EMsg.ClientGetUserStats)
            {
                SourceJobID = jobId
            };
            req.Body.game_id = gameId;
            req.Body.schema_local_version = -1;
            req.Body.crc_stats = 0;
            req.Body.steam_id_for_user = steamId64;

            _steamClient.Send(req);

            try
            {
                resp = await waitTask;
            }
            catch
            {
                return null;
            }

            if ((EResult)resp.eresult == EResult.OK)
                break;

            if (attempt == 0)
                await Task.Delay(350);
        }

        if (resp is null || (EResult)resp.eresult != EResult.OK)
            return null;

        var schemaCacheDir = Path.Combine(_storage.RootDirectory, "cache", "schemas");
        var cachedSchemaBin = Path.Combine(schemaCacheDir, $"UserGameStatsSchema_{appId}.bin");

        ParsedSamSchema? schema = null;
        if (resp.schema is { Length: > 0 })
        {
            schema = SamSchemaParser.TryParseSchemaBytes(appId, resp.schema, language);
            try
            {
                Directory.CreateDirectory(schemaCacheDir);
                await File.WriteAllBytesAsync(cachedSchemaBin, resp.schema);
            }
            catch
            {
                // Ignore disk cache write errors
            }
        }

        if (schema is null && _cmSamCache.TryGetValue((steamId, appId), out var previous))
        {
            schema = previous.Schema;
        }

        if (schema is null && File.Exists(cachedSchemaBin))
        {
            schema = SamSchemaParser.TryParseSchemaFile(appId, cachedSchemaBin, language);
        }

        if (schema is null)
        {
            var steamPath = _localSteam.GetSteamInstallPath();
            if (steamPath is not null)
            {
                var diskSchemaPath = Path.Combine(steamPath, "appcache", "stats", $"UserGameStatsSchema_{appId}.bin");
                schema = SamSchemaParser.TryParseSchemaFile(appId, diskSchemaPath, language);
            }
        }

        if (schema is null)
            return null;

        var rawStats = new Dictionary<uint, uint>();
        foreach (var s in resp.stats)
        {
            rawStats[s.stat_id] = s.stat_value;
        }

        var unlockTimes = new Dictionary<(uint StatId, int BitIndex), long>();
        foreach (var block in resp.achievement_blocks)
        {
            for (var bit = 0; bit < block.unlock_time.Count && bit < 32; bit++)
            {
                var ts = block.unlock_time[bit];
                if (ts > 0)
                {
                    unlockTimes[(block.achievement_id, bit)] = ts;
                    if (!rawStats.TryGetValue(block.achievement_id, out var existingMask))
                        existingMask = 0;
                    rawStats[block.achievement_id] = existingMask | (1u << bit);
                }
            }
        }

        _cmSamCache[(steamId, appId)] = new CachedSamSessionState
        {
            CrcStats = resp.crc_stats,
            Schema = schema,
            RawStats = rawStats,
            UnlockTimes = unlockTimes
        };

        return await _samParser.ComposeSamDataAsync(
            appId,
            fallbackGameName,
            "steamkit_cm",
            schema,
            rawStats,
            unlockTimes);
    }

    private async Task<CMsgClientStoreUserStatsResponse> SendStoreUserStats2CoreAsync(
        string steamId,
        int appId,
        uint crcStats,
        Dictionary<uint, uint> statMutations)
    {
        if (!_isCmLoggedOn || _steamClient is null || _statsHandler is null)
            throw new InvalidOperationException("Chưa kết nối tới máy chủ Steam CM.");

        if (!ulong.TryParse(steamId, out var steamId64))
            throw new InvalidOperationException("SteamID không hợp lệ.");

        var gameId = new GameID((uint)appId).ToUInt64();
        var jobId = _steamClient.GetNextJobID();
        using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var waitStore = _statsHandler.WaitStoreStatsAsync(jobId.Value, gameId, cts.Token);

        // CRITICAL: Must use EMsg.ClientStoreUserStats2 (5466) for CMsgClientStoreUserStats2 protobuf!
        var storeMsg = new ClientMsgProtobuf<CMsgClientStoreUserStats2>(EMsg.ClientStoreUserStats2)
        {
            SourceJobID = jobId
        };
        storeMsg.Body.game_id = gameId;
        storeMsg.Body.settor_steam_id = steamId64;
        storeMsg.Body.settee_steam_id = steamId64;
        storeMsg.Body.crc_stats = crcStats;
        storeMsg.Body.explicit_reset = false;

        foreach (var (statId, statValue) in statMutations)
        {
            storeMsg.Body.stats.Add(new CMsgClientStoreUserStats2.Stats
            {
                stat_id = statId,
                stat_value = statValue
            });
        }

        _steamClient.Send(storeMsg);
        return await waitStore;
    }

    private void UpdateCachedGameAchievementCounts(string steamId, int appId, GameSamData sam)
    {
        if (!_memoryGamesCache.TryGetValue(steamId, out var list))
            return;

        var item = list.FirstOrDefault(g => g.AppId == appId);
        if (item is not null)
        {
            item.AchievementsTotal = sam.Achievements.Count;
            item.AchievementsUnlocked = sam.Achievements.Count(a => a.Achieved);
        }
    }

    private static EPersonaState MapToSteamPersonaState(string state) => state switch
    {
        PersonaStates.Busy => EPersonaState.Busy,
        PersonaStates.Away => EPersonaState.Away,
        PersonaStates.Snooze => EPersonaState.Snooze,
        PersonaStates.LookingToTrade => EPersonaState.LookingToTrade,
        PersonaStates.LookingToPlay => EPersonaState.LookingToPlay,
        PersonaStates.Invisible => EPersonaState.Invisible,
        _ => EPersonaState.Online
    };

    private static string TranslateAuthError(EResult result, string fallback) => result switch
    {
        EResult.InvalidPassword => "Sai tên đăng nhập hoặc mật khẩu Steam.",
        EResult.AccountNotFound => "Không tìm thấy tài khoản Steam này.",
        EResult.RateLimitExceeded => "Quá nhiều lần thử đăng nhập. Vui lòng đợi ít phút rồi thử lại.",
        EResult.TwoFactorCodeMismatch => "Mã Steam Guard không chính xác.",
        EResult.InvalidLoginAuthCode => "Mã xác thực email không chính xác.",
        EResult.Expired => "Phiên xác thực đã hết hạn.",
        _ => $"Đăng nhập thất bại ({result}): {fallback}"
    };

    public void Dispose()
    {
        foreach (var qr in _qrSessions.Values)
            qr.Dispose();
        foreach (var g in _pendingGuards.Values)
            g.Dispose();

        TearDownActiveCmConnectionLocked();
        _sessionGate.Dispose();
        _samGate.Dispose();
    }
}
