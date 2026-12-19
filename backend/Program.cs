// Copyright (c) 2026 @uziii2208 — MIT License
// Dual-Mode Entrypoint for Uziii Steam Manager (.NET 10 Kestrel Steam Engine + Frameless Windows WebView2 Shell)

using System.Diagnostics;
using System.IO.Compression;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using System.Windows.Forms;
using Microsoft.AspNetCore.Builder;
using Microsoft.AspNetCore.Hosting;
using Microsoft.AspNetCore.Http;
using Microsoft.Extensions.FileProviders;
using Microsoft.Extensions.Hosting;
using Microsoft.Extensions.Logging;
using UziiiSteamManager.Models;
using UziiiSteamManager.Services;
using UziiiSteamManager.Shell;

namespace UziiiSteamManager;

internal static class Program
{
    private sealed record OpenUrlPayload(string? Url);
    private sealed record QrCancelPayload(string? SessionId);
    private sealed record LocalConnectPayload(string? SteamId);
    private sealed record IdlingBatchPayload(int? AppId, List<int>? AppIds);
    private sealed record AutoIdleFlexPayload(List<int>? AppIds, List<int>? AutoIdleAppIds, bool? Enabled, bool? AutoIdleEnabled);
    private sealed record SamCommitAchievementEntry(string Id, bool Achieved);
    private sealed record SamCommitPayloadDto(int AppId, List<SamCommitAchievementEntry>? Achievements, List<SamStatMutation>? Stats);
    private sealed record SamResetPayloadDto(int AppId, bool ResetStats);

    [STAThread]
    public static int Main(string[] args)
    {
        var headless = args.Any(a => string.Equals(a, "--headless", StringComparison.OrdinalIgnoreCase));
        var requestedPort = ParseIntArg(args, "--port") ?? 47821;
        var uiDirArg = ParseStringArg(args, "--ui-dir");

        var port = EnsureAvailablePort(requestedPort, allowFallback: !headless);
        var serverUrl = $"http://127.0.0.1:{port}";

        var httpClient = new HttpClient
        {
            Timeout = TimeSpan.FromSeconds(25)
        };
        httpClient.DefaultRequestHeaders.UserAgent.ParseAdd("UltraSteamManager/1.1 (+https://github.com/uziii2208)");

        var storage = new StorageService();
        var samParser = new SamSchemaParser(httpClient);
        var localSteam = new LocalSteamService(httpClient, samParser);
        var artwork = new ArtworkResolverService(httpClient, storage, localSteam);
        var freeGames = new FreeGamesService(httpClient);
        var steamEngine = new SteamKitEngine(storage, localSteam, samParser, artwork);
        var discordRpc = new DiscordRpcService(httpClient, storage, steamEngine, artwork);
        var automation = new AutomationEngine(storage, localSteam, steamEngine, discordRpc, freeGames)
        {
            IsDesktopWebView = !headless
        };
        var windowBridge = new WindowControlBridge();

        var builder = WebApplication.CreateBuilder(new WebApplicationOptions
        {
            Args = args,
            ContentRootPath = AppContext.BaseDirectory
        });

        builder.Logging.ClearProviders();
        if (headless)
        {
            builder.Logging.AddSimpleConsole(opts =>
            {
                opts.SingleLine = true;
                opts.TimestampFormat = "HH:mm:ss ";
            });
            builder.Logging.SetMinimumLevel(LogLevel.Information);
        }

        builder.WebHost.UseUrls(serverUrl);

        var app = builder.Build();

        // Loopback CORS for Next.js development server (`http://localhost:3000` / `http://127.0.0.1:*`)
        app.Use(async (ctx, next) =>
        {
            var origin = ctx.Request.Headers.Origin.ToString();
            if (!string.IsNullOrEmpty(origin) &&
                (origin.StartsWith("http://localhost:", StringComparison.OrdinalIgnoreCase) ||
                 origin.StartsWith("http://127.0.0.1:", StringComparison.OrdinalIgnoreCase)))
            {
                ctx.Response.Headers.AccessControlAllowOrigin = origin;
                ctx.Response.Headers.AccessControlAllowMethods = "GET, POST, PUT, DELETE, OPTIONS";
                ctx.Response.Headers.AccessControlAllowHeaders = "Content-Type, Accept";
            }

            if (HttpMethods.IsOptions(ctx.Request.Method))
            {
                ctx.Response.StatusCode = StatusCodes.Status204NoContent;
                return;
            }

            try
            {
                await next();
            }
            catch (Exception ex)
            {
                if (!ctx.Response.HasStarted)
                {
                    ctx.Response.StatusCode = StatusCodes.Status400BadRequest;
                    ctx.Response.ContentType = "application/json; charset=utf-8";
                    await ctx.Response.WriteAsJsonAsync(new { error = ex.Message, message = ex.Message });
                }
            }
        });

        // ─── Bootstrap & Preferences ──────────────────────────────────────────
        app.MapGet("/api/bootstrap", () => Results.Ok(automation.GetBootstrapState()));

        var handlePreferences = async (HttpContext ctx) =>
        {
            using var doc = await JsonDocument.ParseAsync(ctx.Request.Body);
            var updated = storage.UpdatePreferences(p => p.ApplyJsonPatch(doc.RootElement));
            discordRpc.TriggerSync();
            return Results.Ok(updated);
        };
        app.MapPost("/api/preferences", handlePreferences);
        app.MapPut("/api/preferences", handlePreferences);

        // ─── Desktop Window Frame Controls ────────────────────────────────────
        app.MapGet("/api/window/state", () => Results.Ok(windowBridge.GetState()));
        app.MapPost("/api/window/minimize", () =>
        {
            windowBridge.Minimize();
            return Results.NoContent();
        });
        app.MapPost("/api/window/maximize", () => Results.Ok(windowBridge.ToggleMaximize()));
        app.MapPost("/api/window/close", () =>
        {
            windowBridge.Close();
            return Results.NoContent();
        });
        app.MapPost("/api/window/drag", () =>
        {
            windowBridge.Drag();
            return Results.NoContent();
        });
        app.MapPost("/api/window/open-url", (OpenUrlPayload req) =>
        {
            if (!string.IsNullOrWhiteSpace(req.Url) &&
                Uri.TryCreate(req.Url, UriKind.Absolute, out var uri) &&
                (uri.Scheme == Uri.UriSchemeHttp || uri.Scheme == Uri.UriSchemeHttps))
            {
                Process.Start(new ProcessStartInfo(uri.ToString()) { UseShellExecute = true });
            }
            return Results.NoContent();
        });

        // ─── Authentication & Sessions (/api/auth/*) ──────────────────────────
        app.MapGet("/api/auth/local-accounts", async () =>
            Results.Ok(await localSteam.GetLocalAccountCandidatesAsync()));

        var handleLocalConnect = async (LocalConnectPayload req) =>
        {
            var steamId = req.SteamId;
            if (string.IsNullOrWhiteSpace(steamId))
            {
                var candidates = await localSteam.GetLocalAccountCandidatesAsync();
                steamId = candidates.FirstOrDefault(c => c.MostRecent)?.SteamId
                          ?? candidates.FirstOrDefault()?.SteamId;
            }
            if (string.IsNullOrWhiteSpace(steamId))
                return Results.BadRequest(new { message = "Không tìm thấy tài khoản Steam nào trên máy tính này." });

            var profile = await steamEngine.SelectLocalAccountAsync(steamId);
            return Results.Ok(profile);
        };
        app.MapPost("/api/auth/local", handleLocalConnect);
        app.MapPost("/api/auth/local-select", handleLocalConnect);

        app.MapPost("/api/auth/qr/start", async () =>
            Results.Ok(await steamEngine.StartQrLoginAsync()));

        app.MapGet("/api/auth/qr/status", (string sessionId) =>
            Results.Ok(steamEngine.GetQrSessionStatus(sessionId)));
        app.MapGet("/api/auth/qr/status/{sessionId}", (string sessionId) =>
            Results.Ok(steamEngine.GetQrSessionStatus(sessionId)));

        app.MapPost("/api/auth/qr/cancel", (QrCancelPayload req) =>
        {
            if (!string.IsNullOrWhiteSpace(req.SessionId))
                steamEngine.CancelQrSession(req.SessionId);
            return Results.NoContent();
        });
        app.MapPost("/api/auth/qr/cancel/{sessionId}", (string sessionId) =>
        {
            steamEngine.CancelQrSession(sessionId);
            return Results.NoContent();
        });

        app.MapPost("/api/auth/login", async (CredentialsLoginRequest req) =>
            Results.Ok(await steamEngine.LoginWithCredentialsAsync(req.Username, req.Password)));

        app.MapPost("/api/auth/guard", async (GuardCodeRequest req) =>
            Results.Ok(await steamEngine.SubmitGuardCodeAsync(req.PendingId, req.Code)));

        app.MapPost("/api/auth/switch", async (AccountKeyRequest req) =>
        {
            var profile = await steamEngine.SwitchAccountAsync(req.Key);
            return profile is not null
                ? Results.Ok(profile)
                : Results.NotFound(new { message = "Không tìm thấy phiên đã lưu cho tài khoản này." });
        });

        app.MapPost("/api/auth/remove", async (AccountKeyRequest req) =>
        {
            var active = steamEngine.GetActiveAccount();
            if (active is not null && string.Equals(active.Key, req.Key, StringComparison.OrdinalIgnoreCase))
            {
                await steamEngine.LogoutAccountAsync(req.Key);
            }
            else
            {
                storage.RemoveAccount(req.Key);
            }
            return Results.NoContent();
        });

        app.MapPost("/api/auth/logout", async (HttpContext ctx) =>
        {
            string? key = null;
            if (ctx.Request.ContentLength is > 0)
            {
                try
                {
                    var body = await ctx.Request.ReadFromJsonAsync<AccountKeyRequest>();
                    key = body?.Key;
                }
                catch
                {
                    // Empty or optional body
                }
            }
            key ??= steamEngine.GetActiveAccount()?.Key;
            if (!string.IsNullOrWhiteSpace(key))
            {
                automation.StopTimedUnlocker();
                automation.StopCardFarmer();
                await steamEngine.LogoutAccountAsync(key);
            }
            return Results.NoContent();
        });

        var handlePresence = (PresenceUpdateRequest req) =>
        {
            var updated = steamEngine.UpdatePresence(req.PersonaState, req.CustomStatus);
            return updated is not null
                ? Results.Ok(updated)
                : Results.BadRequest(new { message = "Chưa có tài khoản nào đang đăng nhập." });
        };
        app.MapPost("/api/auth/persona", handlePresence);
        app.MapPost("/api/account/presence", handlePresence);

        // ─── Games, Artwork & Favorites ───────────────────────────────────────
        app.MapGet("/api/games", async (bool? refresh) =>
            Results.Ok(await steamEngine.GetGamesLibraryAsync(refresh == true)));

        app.MapGet("/api/art/{appId:int}/{kind}", async (int appId, string kind, HttpContext ctx) =>
        {
            var (localFile, redirectUrl) = await artwork.ResolveArtEndpointAsync(appId, kind);
            if (localFile is not null && File.Exists(localFile))
            {
                ctx.Response.Headers.CacheControl = "public, max-age=86400";
                var ext = Path.GetExtension(localFile).ToLowerInvariant();
                var mime = ext switch
                {
                    ".png" => "image/png",
                    ".webp" => "image/webp",
                    _ => "image/jpeg"
                };
                return Results.File(localFile, mime);
            }

            if (!string.IsNullOrWhiteSpace(redirectUrl))
            {
                ctx.Response.Headers.CacheControl = "public, max-age=86400";
                return Results.Redirect(redirectUrl, permanent: false);
            }

            return Results.NotFound();
        });

        app.MapPost("/api/favorites/toggle", (AppIdRequest req) =>
            Results.Ok(new { favorites = storage.ToggleFavorite(req.AppId) }));

        // ─── Idling & Auto-Idle (/api/idling/*) ───────────────────────────────
        app.MapGet("/api/idling/status", () => Results.Ok(steamEngine.GetIdlingStatus()));

        app.MapPost("/api/idling/toggle", (AppIdRequest req) =>
        {
            var status = steamEngine.ToggleIdlingApp(req.AppId);
            discordRpc.TriggerSync();
            return Results.Ok(status);
        });

        app.MapPost("/api/idling/start", (IdlingBatchPayload req) =>
        {
            var current = steamEngine.GetIdlingStatus().ActiveAppIds.ToHashSet();
            if (req.AppIds is { Count: > 0 })
            {
                foreach (var id in req.AppIds) current.Add(id);
            }
            else if (req.AppId is > 0)
            {
                current.Add(req.AppId.Value);
            }
            var status = steamEngine.SetIdlingApps(current);
            discordRpc.TriggerSync();
            return Results.Ok(status);
        });

        app.MapPost("/api/idling/stop", (IdlingBatchPayload req) =>
        {
            var current = steamEngine.GetIdlingStatus().ActiveAppIds.ToHashSet();
            if (req.AppIds is { Count: > 0 })
            {
                foreach (var id in req.AppIds) current.Remove(id);
            }
            else if (req.AppId is > 0)
            {
                current.Remove(req.AppId.Value);
            }
            var status = steamEngine.SetIdlingApps(current);
            discordRpc.TriggerSync();
            return Results.Ok(status);
        });

        app.MapPost("/api/idling/set", (AppIdListRequest req) =>
        {
            var status = steamEngine.SetIdlingApps(req.AppIds ?? []);
            discordRpc.TriggerSync();
            return Results.Ok(status);
        });

        app.MapPost("/api/idling/rotate", () =>
        {
            var status = steamEngine.RotateIdlingBatchNow();
            discordRpc.TriggerSync();
            return Results.Ok(status);
        });

        app.MapPost("/api/idling/stop-all", () =>
        {
            var status = steamEngine.StopAllIdling();
            discordRpc.TriggerSync();
            return Results.Ok(status);
        });

        var handleAutoIdle = (AutoIdleFlexPayload req) =>
        {
            var existing = storage.GetAutoIdleConfig();
            var nextIds = req.AppIds ?? req.AutoIdleAppIds ?? existing.AutoIdleAppIds;
            var nextEnabled = req.Enabled ?? req.AutoIdleEnabled ?? existing.AutoIdleEnabled;
            return Results.Ok(steamEngine.SetAutoIdleList(nextIds, nextEnabled));
        };
        app.MapPost("/api/idling/auto", handleAutoIdle);
        app.MapPost("/api/idling/auto-list", handleAutoIdle);

        // ─── Free Games & Giveaways + Discord RPC (/api/free-games/*, /api/discord/*) ───
        app.MapGet("/api/free-games", async (bool? refresh) =>
        {
            var lang = storage.GetPreferences().Language;
            return Results.Ok(await freeGames.GetFreeEventsAsync(lang, refresh == true));
        });

        app.MapPost("/api/free-games/claim", async (FreeClaimRequest req) =>
        {
            var (granted, message) = await steamEngine.ClaimFreeLicenseAsync(req.AppId, req.ParentAppId);
            return Results.Ok(new { granted, message });
        });

        app.MapGet("/api/discord/status", () => Results.Ok(discordRpc.GetStatus()));

        // ─── SAM Achievement & Stat Manager (/api/sam/*) ──────────────────────
        app.MapGet("/api/sam/{appId:int}", async (int appId) =>
            Results.Ok(await steamEngine.GetSamDataAsync(appId)));
        app.MapGet("/api/sam", async (int appId) =>
            Results.Ok(await steamEngine.GetSamDataAsync(appId)));

        var handleSamCommit = async (SamCommitPayloadDto req) =>
        {
            GameSamData? result = null;
            if (req.Achievements is { Count: > 0 })
            {
                var unlockIds = req.Achievements.Where(a => a.Achieved).Select(a => a.Id).ToList();
                var lockIds = req.Achievements.Where(a => !a.Achieved).Select(a => a.Id).ToList();
                result = await steamEngine.UpdateSamAchievementsAsync(req.AppId, unlockIds, lockIds);
            }
            if (req.Stats is { Count: > 0 })
            {
                result = await steamEngine.UpdateSamStatsAsync(req.AppId, req.Stats);
            }
            result ??= await steamEngine.GetSamDataAsync(req.AppId);
            return Results.Ok(result);
        };
        app.MapPost("/api/sam/commit", handleSamCommit);
        app.MapPost("/api/sam/{appId:int}/commit", async (int appId, SamCommitPayloadDto req) =>
            await handleSamCommit(req with { AppId = appId }));

        app.MapPost("/api/sam/{appId:int}/achievements", async (int appId, SamAchievementsUpdateRequest req) =>
            Results.Ok(await steamEngine.UpdateSamAchievementsAsync(appId, req.UnlockIds ?? [], req.LockIds ?? [])));

        app.MapPost("/api/sam/{appId:int}/stats", async (int appId, SamStatsUpdateRequest req) =>
            Results.Ok(await steamEngine.UpdateSamStatsAsync(appId, req.Updates ?? [])));

        app.MapPost("/api/sam/reset", async (SamResetPayloadDto req) =>
        {
            var current = await steamEngine.GetSamDataAsync(req.AppId);
            var allLockIds = current.Achievements
                .Where(a => !a.ProtectedByServer && a.Achieved)
                .Select(a => a.Id)
                .ToList();
            var updated = allLockIds.Count > 0
                ? await steamEngine.UpdateSamAchievementsAsync(req.AppId, [], allLockIds)
                : current;

            if (req.ResetStats && updated.Stats.Count > 0)
            {
                var zeroStats = updated.Stats
                    .Where(s => !s.ProtectedByServer && !s.IncrementOnly)
                    .Select(s => new SamStatMutation(s.Id, 0))
                    .ToList();
                if (zeroStats.Count > 0)
                    updated = await steamEngine.UpdateSamStatsAsync(req.AppId, zeroStats);
            }
            return Results.Ok(updated);
        });

        // ─── Timed Achievement Unlocker (/api/unlocker/*) ─────────────────────
        app.MapGet("/api/unlocker/status", () => Results.Ok(automation.GetTimedUnlockerState()));

        app.MapPost("/api/unlocker/config", (TimedUnlockerConfigRequest req) =>
            Results.Ok(automation.UpdateUnlockerConfig(req)));

        app.MapPost("/api/unlocker/start", async (HttpContext ctx) =>
        {
            if (ctx.Request.ContentLength is > 2)
            {
                try
                {
                    using var doc = await JsonDocument.ParseAsync(ctx.Request.Body);
                    var cur = automation.GetTimedUnlockerState();
                    var root = doc.RootElement;
                    if (root.ValueKind == JsonValueKind.Object && root.EnumerateObject().Any())
                    {
                        var queue = root.TryGetProperty("queue", out var qEl)
                            ? JsonSerializer.Deserialize<List<QueuedGameRef>>(qEl.GetRawText()) ?? cur.Queue
                            : cur.Queue;
                        var minSec = root.TryGetProperty("intervalMinSec", out var minEl) && minEl.TryGetInt32(out var minV)
                            ? minV
                            : cur.IntervalMinSec;
                        var maxSec = root.TryGetProperty("intervalMaxSec", out var maxEl) && maxEl.TryGetInt32(out var maxV)
                            ? maxV
                            : cur.IntervalMaxSec;
                        var idle = root.TryGetProperty("idleWhileUnlocking", out var idleEl) &&
                                   (idleEl.ValueKind == JsonValueKind.True || idleEl.ValueKind == JsonValueKind.False)
                            ? idleEl.GetBoolean()
                            : cur.IdleWhileUnlocking;
                        var skip = root.TryGetProperty("skipHidden", out var skipEl) &&
                                   (skipEl.ValueKind == JsonValueKind.True || skipEl.ValueKind == JsonValueKind.False)
                            ? skipEl.GetBoolean()
                            : cur.SkipHidden;

                        automation.UpdateUnlockerConfig(new TimedUnlockerConfigRequest(queue, minSec, maxSec, idle, skip));
                    }
                }
                catch
                {
                    // Proceed with existing config
                }
            }
            return Results.Ok(automation.StartTimedUnlocker());
        });

        app.MapPost("/api/unlocker/stop", () => Results.Ok(automation.StopTimedUnlocker()));

        // ─── Card Farmer (/api/farmer/*) ──────────────────────────────────────
        app.MapGet("/api/farmer/status", () => Results.Ok(automation.GetCardFarmerState()));
        app.MapPost("/api/farmer/scan", async () => Results.Ok(await automation.ScanBadgeDropsAsync()));
        app.MapPost("/api/farmer/start", async () => Results.Ok(await automation.StartCardFarmerAsync()));
        app.MapPost("/api/farmer/stop", () => Results.Ok(automation.StopCardFarmer()));

        // ─── Static UI Hosting for Desktop WebView2 Mode ──────────────────────
        var uiDir = ResolveUiDirectory(uiDirArg);
        if (uiDir is not null)
        {
            var provider = new PhysicalFileProvider(uiDir);
            app.UseDefaultFiles(new DefaultFilesOptions { FileProvider = provider });
            app.UseStaticFiles(new StaticFileOptions
            {
                FileProvider = provider,
                OnPrepareResponse = static ctx =>
                {
                    var reqPath = ctx.Context.Request.Path.Value;
                    if (!string.IsNullOrEmpty(reqPath) &&
                        reqPath.StartsWith("/_next/static/", StringComparison.OrdinalIgnoreCase))
                    {
                        ctx.Context.Response.Headers.CacheControl = "public, max-age=31536000, immutable";
                    }
                }
            });

            app.MapFallback(async ctx =>
            {
                if (ctx.Request.Path.StartsWithSegments("/api"))
                {
                    ctx.Response.StatusCode = StatusCodes.Status404NotFound;
                    return;
                }

                var reqPath = ctx.Request.Path.Value?.Trim('/') ?? string.Empty;
                var candidates = string.IsNullOrEmpty(reqPath)
                    ? new[] { "index.html" }
                    : new[] { $"{reqPath}.html", Path.Combine(reqPath, "index.html"), "index.html" };

                foreach (var rel in candidates)
                {
                    var full = Path.Combine(uiDir, rel);
                    if (File.Exists(full))
                    {
                        ctx.Response.ContentType = "text/html; charset=utf-8";
                        await ctx.Response.SendFileAsync(full);
                        return;
                    }
                }

                ctx.Response.StatusCode = StatusCodes.Status404NotFound;
            });
        }

        // Kick off background saved-account session auto-resume + live Free Steam Giveaways pre-warm
        _ = Task.Run(async () =>
        {
            try
            {
                _ = freeGames.GetFreeEventsAsync(storage.GetPreferences().Language, forceRefresh: false);
                await steamEngine.InitializeAndAutoResumeAsync();
                discordRpc.TriggerSync();
            }
            catch (Exception ex)
            {
                Debug.WriteLine($"[Ultra] Auto-resume skipped: {ex.Message}");
            }
        });

        if (headless)
        {
            Console.WriteLine($"[Ultra Steam Engine] Listening on {serverUrl} (headless mode)");
            app.Run();
            discordRpc.Dispose();
            automation.Dispose();
            steamEngine.Dispose();
            return 0;
        }

        // Desktop WebView2 Mode: run Kestrel in background + WinForms STA loop on main thread
        app.StartAsync().GetAwaiter().GetResult();
        try
        {
            ApplicationConfiguration.Initialize();
            using var shell = new DesktopShellForm(serverUrl, storage, windowBridge);
            Application.Run(shell);
        }
        finally
        {
            discordRpc.Dispose();
            automation.Dispose();
            steamEngine.Dispose();
            try
            {
                app.StopAsync(TimeSpan.FromSeconds(3)).GetAwaiter().GetResult();
            }
            catch
            {
                // Ignore shutdown timeout
            }
        }

        return 0;
    }

    private static string? ResolveUiDirectory(string? explicitArg)
    {
        if (!string.IsNullOrWhiteSpace(explicitArg))
        {
            var explicitFull = Path.GetFullPath(explicitArg);
            if (Directory.Exists(explicitFull))
                return explicitFull;
        }

        var localWwwroot = Path.Combine(AppContext.BaseDirectory, "wwwroot");
        if (Directory.Exists(localWwwroot) && File.Exists(Path.Combine(localWwwroot, "index.html")))
            return localWwwroot;

        // Single-file standalone .exe mode: extract embedded Next.js static bundle once into %LOCALAPPDATA%
        var embeddedUi = TryExtractEmbeddedUiBundle();
        if (embeddedUi is not null)
            return embeddedUi;

        var devOut = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", "out"));
        return Directory.Exists(devOut) ? devOut : null;
    }

    private static string? TryExtractEmbeddedUiBundle()
    {
        try
        {
            var asm = typeof(Program).Assembly;
            using var resStream = asm.GetManifestResourceStream("UziiiSteamManager.wwwroot.zip");
            if (resStream is null)
                return null;

            using var ms = new MemoryStream();
            resStream.CopyTo(ms);
            var zipBytes = ms.ToArray();
            var hashHex = Convert.ToHexString(SHA256.HashData(zipBytes))[..12].ToLowerInvariant();

            var cacheRoot = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "UltraSteamManager",
                "ui-bundle");
            var targetDir = Path.Combine(cacheRoot, hashHex);
            var readyMarker = Path.Combine(targetDir, ".ready");

            if (File.Exists(readyMarker) && File.Exists(Path.Combine(targetDir, "index.html")))
                return targetDir;

            Directory.CreateDirectory(cacheRoot);
            var stagingDir = Path.Combine(cacheRoot, $".tmp-{hashHex}-{Environment.ProcessId}");
            if (Directory.Exists(stagingDir))
                Directory.Delete(stagingDir, recursive: true);
            Directory.CreateDirectory(stagingDir);

            var fullStagingPrefix = Path.GetFullPath(stagingDir)
                .TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar) + Path.DirectorySeparatorChar;

            ms.Position = 0;
            using (var archive = new ZipArchive(ms, ZipArchiveMode.Read, leaveOpen: false))
            {
                foreach (var entry in archive.Entries)
                {
                    var normalizedRel = entry.FullName.Replace('/', Path.DirectorySeparatorChar)
                        .TrimStart(Path.DirectorySeparatorChar);
                    if (string.IsNullOrWhiteSpace(normalizedRel))
                        continue;

                    var destPath = Path.GetFullPath(Path.Combine(stagingDir, normalizedRel));
                    if (!destPath.StartsWith(fullStagingPrefix, StringComparison.OrdinalIgnoreCase))
                        continue;

                    if (entry.FullName.EndsWith('/') || entry.FullName.EndsWith('\\') || string.IsNullOrEmpty(entry.Name))
                    {
                        Directory.CreateDirectory(destPath);
                        continue;
                    }

                    var parent = Path.GetDirectoryName(destPath);
                    if (!string.IsNullOrEmpty(parent))
                        Directory.CreateDirectory(parent);
                    entry.ExtractToFile(destPath, overwrite: true);
                }
            }

            File.WriteAllText(Path.Combine(stagingDir, ".ready"), hashHex);

            if (Directory.Exists(targetDir))
                Directory.Delete(targetDir, recursive: true);
            Directory.Move(stagingDir, targetDir);

            // Clean up stale cached UI versions in background
            foreach (var dir in Directory.GetDirectories(cacheRoot))
            {
                var name = Path.GetFileName(dir);
                if (!string.Equals(name, hashHex, StringComparison.OrdinalIgnoreCase) && !name.StartsWith(".tmp-", StringComparison.Ordinal))
                {
                    try { Directory.Delete(dir, recursive: true); } catch { /* ignore in-use */ }
                }
            }

            return targetDir;
        }
        catch (Exception ex)
        {
            Debug.WriteLine($"[Ultra] Embedded UI extraction failed: {ex.Message}");
            return null;
        }
    }

    private static int EnsureAvailablePort(int preferred, bool allowFallback)
    {
        if (IsPortFree(preferred) || !allowFallback)
            return preferred;

        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var port = ((IPEndPoint)listener.LocalEndpoint).Port;
        listener.Stop();
        return port;
    }

    private static bool IsPortFree(int port)
    {
        try
        {
            using var listener = new TcpListener(IPAddress.Loopback, port);
            listener.Start();
            listener.Stop();
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static string? ParseStringArg(string[] args, string flag)
    {
        for (var i = 0; i < args.Length - 1; i++)
        {
            if (string.Equals(args[i], flag, StringComparison.OrdinalIgnoreCase))
                return args[i + 1];
        }
        return null;
    }

    private static int? ParseIntArg(string[] args, string flag)
    {
        var raw = ParseStringArg(args, flag);
        return int.TryParse(raw, out var val) ? val : null;
    }
}
