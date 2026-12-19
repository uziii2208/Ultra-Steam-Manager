// Copyright (c) 2026 @uziii2208 — MIT License
// Persistence & Windows DPAPI Credential Vault under %LOCALAPPDATA%\UziiiSteamManager

using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public sealed class StoredAccountRecord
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

    [JsonPropertyName("encryptedRefreshTokenBase64")]
    public string? EncryptedRefreshTokenBase64 { get; set; }

    [JsonPropertyName("lastUsedUnixMs")]
    public long LastUsedUnixMs { get; set; }

    public AccountProfile ToProfile() => new()
    {
        Key = Key,
        Mode = Mode,
        SteamId = SteamId,
        Username = Username,
        PersonaName = string.IsNullOrWhiteSpace(PersonaName) ? Username : PersonaName,
        AvatarUrl = AvatarUrl,
        PersonaState = PersonaStates.Normalize(PersonaState),
        CustomStatus = CustomStatus
    };
}

public sealed class StoredSessionsDocument
{
    [JsonPropertyName("activeAccountKey")]
    public string? ActiveAccountKey { get; set; }

    [JsonPropertyName("accounts")]
    public List<StoredAccountRecord> Accounts { get; set; } = [];
}

public sealed class StoredTimedUnlockerSettings
{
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
}

public sealed class StoredUserListsDocument
{
    [JsonPropertyName("favorites")]
    public List<int> Favorites { get; set; } = [];

    [JsonPropertyName("autoIdleAppIds")]
    public List<int> AutoIdleAppIds { get; set; } = [];

    [JsonPropertyName("autoIdleEnabled")]
    public bool AutoIdleEnabled { get; set; }

    [JsonPropertyName("timedUnlocker")]
    public StoredTimedUnlockerSettings TimedUnlocker { get; set; } = new();
}

public sealed class StorageService
{
    private static readonly byte[] DpapiEntropy = Encoding.UTF8.GetBytes("UziiiSteamManager.v1.RefreshTokenVault");

    private static readonly JsonSerializerOptions JsonOpts = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = true
    };

    private static readonly JsonSerializerOptions CompactJsonOpts = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = false
    };

    private readonly object _lock = new();
    private readonly string _rootDir;
    private readonly string _cacheDir;
    private readonly string _preferencesPath;
    private readonly string _sessionsPath;
    private readonly string _userListsPath;

    private AppPreferences _preferences;
    private StoredSessionsDocument _sessions;
    private StoredUserListsDocument _userLists;

    public StorageService()
    {
        var localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        _rootDir = Path.Combine(localAppData, "UltraSteamManager");
        _cacheDir = Path.Combine(_rootDir, "cache");
        var isFirstUltraBoot = !Directory.Exists(_rootDir) || !File.Exists(Path.Combine(_rootDir, "sessions.json"));
        Directory.CreateDirectory(_rootDir);
        Directory.CreateDirectory(_cacheDir);

        // Seamless one-time migration from previous UziiiSteamManager directory so user stays logged in!
        if (isFirstUltraBoot)
        {
            var legacyDir = Path.Combine(localAppData, "UziiiSteamManager");
            if (Directory.Exists(legacyDir))
            {
                TryMigrateLegacyDirectory(legacyDir, _rootDir);
            }
        }

        _preferencesPath = Path.Combine(_rootDir, "preferences.json");
        _sessionsPath = Path.Combine(_rootDir, "sessions.json");
        _userListsPath = Path.Combine(_rootDir, "user_lists.json");

        _preferences = LoadOrCreate(_preferencesPath, () => new AppPreferences());
        _sessions = LoadOrCreate(_sessionsPath, () => new StoredSessionsDocument());
        _userLists = LoadOrCreate(_userListsPath, () => new StoredUserListsDocument());
    }

    private static void TryMigrateLegacyDirectory(string sourceDir, string destDir)
    {
        try
        {
            foreach (var fileName in new[] { "preferences.json", "sessions.json", "user_lists.json" })
            {
                var src = Path.Combine(sourceDir, fileName);
                var dst = Path.Combine(destDir, fileName);
                if (File.Exists(src) && !File.Exists(dst))
                {
                    File.Copy(src, dst, overwrite: false);
                }
            }

            var srcCache = Path.Combine(sourceDir, "cache");
            var dstCache = Path.Combine(destDir, "cache");
            if (Directory.Exists(srcCache))
            {
                Directory.CreateDirectory(dstCache);
                foreach (var f in Directory.GetFiles(srcCache))
                {
                    var dstFile = Path.Combine(dstCache, Path.GetFileName(f));
                    if (!File.Exists(dstFile))
                        File.Copy(f, dstFile, overwrite: false);
                }
            }
        }
        catch
        {
            // Non-fatal migration fallback
        }
    }

    public string RootDirectory => _rootDir;

    public AppPreferences GetPreferences()
    {
        lock (_lock)
        {
            return _preferences.Clone();
        }
    }

    public AppPreferences UpdatePreferences(Action<AppPreferences> mutator)
    {
        lock (_lock)
        {
            mutator(_preferences);
            SaveAtomic(_preferencesPath, _preferences);
            return _preferences.Clone();
        }
    }

    public List<AccountProfile> GetSavedAccountProfiles()
    {
        lock (_lock)
        {
            return _sessions.Accounts
                .OrderByDescending(a => a.LastUsedUnixMs)
                .Select(a => a.ToProfile())
                .ToList();
        }
    }

    public string? GetActiveAccountKey()
    {
        lock (_lock)
        {
            return _sessions.ActiveAccountKey;
        }
    }

    public StoredAccountRecord? GetStoredAccount(string key)
    {
        lock (_lock)
        {
            var hit = _sessions.Accounts.FirstOrDefault(a =>
                string.Equals(a.Key, key, StringComparison.OrdinalIgnoreCase));
            return hit is null ? null : CloneRecord(hit);
        }
    }

    public AccountProfile UpsertAccount(
        AccountProfile profile,
        string? plainRefreshToken,
        bool setActive = true)
    {
        lock (_lock)
        {
            var existing = _sessions.Accounts.FirstOrDefault(a =>
                string.Equals(a.Key, profile.Key, StringComparison.OrdinalIgnoreCase));

            if (existing is null)
            {
                existing = new StoredAccountRecord { Key = profile.Key };
                _sessions.Accounts.Add(existing);
            }

            existing.Mode = profile.Mode;
            existing.SteamId = profile.SteamId;
            existing.Username = profile.Username;
            existing.PersonaName = profile.PersonaName;
            existing.AvatarUrl = profile.AvatarUrl ?? existing.AvatarUrl;
            existing.PersonaState = PersonaStates.Normalize(profile.PersonaState);
            existing.CustomStatus = profile.CustomStatus;
            existing.LastUsedUnixMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

            if (!string.IsNullOrEmpty(plainRefreshToken))
            {
                existing.EncryptedRefreshTokenBase64 = ProtectSecret(plainRefreshToken);
            }

            if (setActive)
            {
                _sessions.ActiveAccountKey = existing.Key;
            }

            SaveAtomic(_sessionsPath, _sessions);
            return existing.ToProfile();
        }
    }

    public void SetActiveAccountKey(string? key)
    {
        lock (_lock)
        {
            _sessions.ActiveAccountKey = key;
            if (!string.IsNullOrWhiteSpace(key))
            {
                var hit = _sessions.Accounts.FirstOrDefault(a =>
                    string.Equals(a.Key, key, StringComparison.OrdinalIgnoreCase));
                if (hit is not null)
                {
                    hit.LastUsedUnixMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                }
            }
            SaveAtomic(_sessionsPath, _sessions);
        }
    }

    public void RemoveAccount(string key)
    {
        lock (_lock)
        {
            _sessions.Accounts.RemoveAll(a =>
                string.Equals(a.Key, key, StringComparison.OrdinalIgnoreCase));

            if (string.Equals(_sessions.ActiveAccountKey, key, StringComparison.OrdinalIgnoreCase))
            {
                _sessions.ActiveAccountKey = _sessions.Accounts
                    .OrderByDescending(a => a.LastUsedUnixMs)
                    .Select(a => a.Key)
                    .FirstOrDefault();
            }

            SaveAtomic(_sessionsPath, _sessions);
        }
    }

    public string? DecryptRefreshToken(StoredAccountRecord record)
    {
        if (string.IsNullOrWhiteSpace(record.EncryptedRefreshTokenBase64))
            return null;

        return UnprotectSecret(record.EncryptedRefreshTokenBase64);
    }

    public List<int> GetFavorites()
    {
        lock (_lock)
        {
            return [.. _userLists.Favorites];
        }
    }

    public List<int> ToggleFavorite(int appId)
    {
        lock (_lock)
        {
            if (!_userLists.Favorites.Remove(appId))
            {
                _userLists.Favorites.Add(appId);
            }
            SaveAtomic(_userListsPath, _userLists);
            return [.. _userLists.Favorites];
        }
    }

    public (List<int> AutoIdleAppIds, bool AutoIdleEnabled) GetAutoIdleConfig()
    {
        lock (_lock)
        {
            return ([.. _userLists.AutoIdleAppIds], _userLists.AutoIdleEnabled);
        }
    }

    public void SetAutoIdleConfig(IEnumerable<int> appIds, bool enabled)
    {
        lock (_lock)
        {
            _userLists.AutoIdleAppIds = appIds
                .Where(id => id > 0)
                .Distinct()
                .ToList();
            _userLists.AutoIdleEnabled = enabled;
            SaveAtomic(_userListsPath, _userLists);
        }
    }

    public StoredTimedUnlockerSettings GetTimedUnlockerSettings()
    {
        lock (_lock)
        {
            return new StoredTimedUnlockerSettings
            {
                IntervalMinSec = _userLists.TimedUnlocker.IntervalMinSec,
                IntervalMaxSec = _userLists.TimedUnlocker.IntervalMaxSec,
                IdleWhileUnlocking = _userLists.TimedUnlocker.IdleWhileUnlocking,
                SkipHidden = _userLists.TimedUnlocker.SkipHidden,
                Queue = _userLists.TimedUnlocker.Queue
                    .Select(q => new QueuedGameRef { AppId = q.AppId, Name = q.Name })
                    .ToList()
            };
        }
    }

    public void SaveTimedUnlockerSettings(StoredTimedUnlockerSettings settings)
    {
        lock (_lock)
        {
            _userLists.TimedUnlocker = new StoredTimedUnlockerSettings
            {
                IntervalMinSec = Math.Max(5, settings.IntervalMinSec),
                IntervalMaxSec = Math.Max(Math.Max(5, settings.IntervalMinSec), settings.IntervalMaxSec),
                IdleWhileUnlocking = settings.IdleWhileUnlocking,
                SkipHidden = settings.SkipHidden,
                Queue = settings.Queue
                    .Select(q => new QueuedGameRef { AppId = q.AppId, Name = q.Name })
                    .ToList()
            };
            SaveAtomic(_userListsPath, _userLists);
        }
    }

    public List<GameItem>? LoadCachedGames(string steamId)
    {
        if (string.IsNullOrWhiteSpace(steamId))
            return null;

        var safeId = string.Concat(steamId.Where(char.IsAsciiLetterOrDigit));
        var path = Path.Combine(_cacheDir, $"games_{safeId}.json");
        if (!File.Exists(path))
            return null;

        try
        {
            using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read, bufferSize: 16384);
            return JsonSerializer.Deserialize<List<GameItem>>(fs, CompactJsonOpts);
        }
        catch
        {
            return null;
        }
    }

    public void SaveCachedGames(string steamId, List<GameItem> games)
    {
        if (string.IsNullOrWhiteSpace(steamId))
            return;

        var safeId = string.Concat(steamId.Where(char.IsAsciiLetterOrDigit));
        var path = Path.Combine(_cacheDir, $"games_{safeId}.json");
        lock (_lock)
        {
            SaveAtomic(path, games, CompactJsonOpts);
        }
    }

    private static string ProtectSecret(string plainText)
    {
        var plainBytes = Encoding.UTF8.GetBytes(plainText);
        var encrypted = ProtectedData.Protect(plainBytes, DpapiEntropy, DataProtectionScope.CurrentUser);
        return Convert.ToBase64String(encrypted);
    }

    private static string? UnprotectSecret(string encryptedBase64)
    {
        try
        {
            var cipherBytes = Convert.FromBase64String(encryptedBase64);
            var plainBytes = ProtectedData.Unprotect(cipherBytes, DpapiEntropy, DataProtectionScope.CurrentUser);
            return Encoding.UTF8.GetString(plainBytes);
        }
        catch
        {
            return null;
        }
    }

    private static T LoadOrCreate<T>(string path, Func<T> factory) where T : class
    {
        if (File.Exists(path))
        {
            try
            {
                var raw = File.ReadAllText(path);
                var parsed = JsonSerializer.Deserialize<T>(raw, JsonOpts);
                if (parsed is not null)
                    return parsed;
            }
            catch
            {
                // Fall back to fresh default if corrupted
            }
        }

        var fresh = factory();
        SaveAtomic(path, fresh);
        return fresh;
    }

    private static void SaveAtomic<T>(string path, T payload, JsonSerializerOptions? options = null)
    {
        var tmp = $"{path}.{Guid.NewGuid():N}.tmp";
        try
        {
            using (var fs = new FileStream(tmp, FileMode.Create, FileAccess.Write, FileShare.None, bufferSize: 16384))
            {
                JsonSerializer.Serialize(fs, payload, options ?? JsonOpts);
            }
            File.Move(tmp, path, overwrite: true);
        }
        catch
        {
            try
            {
                if (File.Exists(tmp))
                    File.Delete(tmp);
            }
            catch
            {
                // Ignore temp cleanup failure
            }
            throw;
        }
    }

    private static StoredAccountRecord CloneRecord(StoredAccountRecord src) => new()
    {
        Key = src.Key,
        Mode = src.Mode,
        SteamId = src.SteamId,
        Username = src.Username,
        PersonaName = src.PersonaName,
        AvatarUrl = src.AvatarUrl,
        PersonaState = src.PersonaState,
        CustomStatus = src.CustomStatus,
        EncryptedRefreshTokenBase64 = src.EncryptedRefreshTokenBase64,
        LastUsedUnixMs = src.LastUsedUnixMs
    };
}
