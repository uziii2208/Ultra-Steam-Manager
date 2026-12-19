<div align="center">
  <img src="photos/UltraSteamManager.png" alt="Ultra Steam Manager Logo" width="128" height="128" />

  <h1>Ultra Steam Manager</h1>

  <p>
    <strong>All-in-one freeware Steam Achievement Manager (SAM), 24/7 Game Idler, Trading Card Farmer, -100% Free Giveaway Radar, and Discord Rich Presence desktop client for Windows.</strong>
  </p>

  <p>
    <a href="./README.md"><strong>English</strong></a>
    &nbsp;·&nbsp;
    <a href="./README.vi.md">Tiếng Việt (Bản đầy đủ)</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/release-Open%20Beta%20Version-0ea5e9?style=flat-square" alt="Open Beta Version" />
    <img src="https://img.shields.io/badge/price-100%25%20Freeware-10b981?style=flat-square" alt="100% Freeware" />
    <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-1e293b?style=flat-square" alt="Windows x64" />
    <img src="https://img.shields.io/badge/engine-.NET%2010%20%2B%20WebView2%20%2B%20SteamKit2-6366f1?style=flat-square" alt=".NET 10 + WebView2 + SteamKit2" />
    <a href="https://github.com/uziii2208"><img src="https://img.shields.io/badge/author-%40uziii2208-181717?style=flat-square&logo=github" alt="Author @uziii2208" /></a>
  </p>

  <br />

  <img src="photos/showcase-dashboard.png" alt="Ultra Steam Manager Dashboard — Steam Library, Live Game Idler, Discord RPC, and Polar Aurora WebGL Backdrop" width="100%" />
</div>

<br />

## Why Ultra Steam Manager?

Most Steam power users end up juggling four separate tools from 2014: legacy WinForms SAM for achievements, a headless CLI to idle playtime and farm trading cards, browser bookmarks to catch `-100%` Steam giveaways, and custom scripts to pin a specific game to Discord Rich Presence.

**Ultra Steam Manager** folds all of that into a single frameless Windows desktop app built on `.NET 10`, `SteamKit2`, and `WebView2` — **100% free to use forever, zero paywalls, zero ads, and zero telemetry**. Every theme, custom GLSL WebGL shader, and feature ships unlocked out of the box.

| Capability | Typical Multi-Tool Setup | Ultra Steam Manager |
| :--- | :--- | :--- |
| **Achievement & Stat Editor (SAM)** | Legacy WinForms binary, flat list, no rarity context | Direct `EMsg.ClientStoreUserStats2` sync, 5-tier rarity badges, timed unlocker |
| **Unlimited Library Idling** | 32-game cap or heavy per-game helper processes | Single SteamKit2 CM socket, 1-click **Idle All** with automatic 32-slot batch rotation |
| **Trading Card Farming** | Separate config files & manual badge checks | Built-in badge drop scanner + automated queue |
| **Steam `-100%` Free-to-Keep Radar** | Manual SteamDB / Reddit checking | Live Valve Store scanner with 1-click `FreeLicense` claim |
| **Per-Game Discord Rich Presence** | Shows wrong game when idling multiple titles | Pin any single game via Windows Discord IPC pipe with real cover & elapsed timer |
| **Memory & GPU Footprint** | Electron bloat or 24/7 idle GPU burn | `.NET 10` Workstation GC, WebView2 tray hibernation (`TrySuspendAsync`), `0%` GPU when gaming |

---

## Core Modules

### 1. Next-Gen Achievement & Stat Manager (SAM)
Reads and commits achievements and user stats directly over Valve's User Game Stats (`ClientGetUserStats` / `ClientStoreUserStats2`) with automatic `crc_stats` handling — no need to download or install a 120 GB game just to inspect or fix a bugged achievement.

- **5-Tier Rarity Aura**: Visually ranks achievements by global Steam unlock rate (`Legendary <1%`, `Epic`, `Rare`, `Uncommon`, `Common`) with spoiler blur for hidden achievements.
- **Batch & Timed Unlocker**: Stage individual toggles, unlock/lock all, edit numeric `int`/`float` game stats, or schedule natural randomized unlock intervals via the **Timed Unlocker**.

<p align="center">
  <img src="photos/showcase-sam.png" alt="Ultra Steam Manager SAM Overlay — Cyberpunk 2077 Achievements with 5 Rarity Tiers and Direct Steam CM Sync" width="100%" />
</p>

---

### 2. Live WebGL1 Shader Studio & Custom Typography
Not a static dark mode with swapped hex codes. Ultra Steam Manager includes **10 procedural single-pass GLSL ES 1.00 shaders** (plus 8 clean static themes and 9 Vietnamese-ready fonts) rendered behind translucent obsidian glass surfaces:

- **Signature Collection**: *Imperial Vietnamese Lacquer (`Sơn Mài Hoàng Kim`)*, *Ha Long Bioluminescence (`Vịnh Hạ Long`)*, *Polar Aurora*, *Outrun Synthwave*, *Cosmic Nebula*, *Molten Ember*, *Pelagic Abyss*, *Midnight Sakura*, *Cybernetic Circuit*, and *Obsidian Bullion*.
- **Interactive Preview Stage**: Hover any shader card in **Settings → Themes & Fonts** for an instant `<1 ms` hot-swap live preview, then dial in **Shader Intensity (`30%–135%`)**, **Frame Rate (`24 / 30 / 60 FPS`)**, and **Mouse Parallax** in real time.

<p align="center">
  <img src="photos/showcase-webgl-studio.png" alt="Ultra Steam Manager WebGL1 Shader Studio — Live Outrun Synthwave Preview and Real-Time Shader Controls" width="100%" />
</p>

---

### 3. Steam `-100%` Free-to-Keep Giveaway Hunter
Continuously scans Steam Store promotions for paid games and DLCs temporarily discounted `-100%` (free to keep forever), alongside trending Free-to-Play releases. Claim titles directly into your Steam account in one click via SteamKit2 license requests without opening a browser tab.

<p align="center">
  <img src="photos/showcase-free-games.png" alt="Ultra Steam Manager Free Steam Games Radar — 100% Off Giveaways with Imperial Vietnamese Lacquer WebGL Backdrop" width="100%" />
</p>

---

### 4. Local-First Sign-In & Multi-Account Vault
Sign in however you prefer: scan a **Steam Guard QR Code**, enter credentials with Steam Guard 2FA, or auto-attach directly to your **local Steam Client** session.

- Refresh tokens are encrypted at rest using **Windows DPAPI** (scoped to your Windows user profile) and never leave your machine.
- Switch between multiple saved Steam accounts instantly without re-authenticating.

<p align="center">
  <img src="photos/showcase-signin.png" alt="Ultra Steam Manager Sign-In Screen — Steam Guard QR Code, Local Client Attach, and Ha Long Bioluminescence WebGL" width="100%" />
</p>

---

## Engineered to Stay Light in Task Manager

A background Steam utility should never steal FPS or RAM from the game you are actually playing.

- **Workstation GC on `.NET 10`**: Explicitly disables `ServerGarbageCollection` so the local SteamKit2 engine never hoards multi-core GC heaps.
- **WebView2 Tray Hibernation**: Minimizing or closing to the Windows system tray drops WebView2 to `CoreWebView2MemoryUsageTargetLevel.Low`, invokes `TrySuspendAsync()`, and trims the process working set (`EmptyWorkingSet`) while in-process C# idling keeps running over a single socket.
- **Zero-GPU Gaming Auto-Pause**: All WebGL shaders automatically freeze to **0% GPU / 0% CPU** the moment the window is hidden or unfocused (e.g. when you Alt-Tab into a fullscreen game) and recover cleanly from DirectX/Vulkan `webglcontextlost`.
- **Lean UI Rendering**: Prioritizes `1x` (`600×900`) Steam capsules over redundant `2x` bitmaps (`-75%` decoded image RAM), paginates large libraries and 1,000+ achievement lists via `IntersectionObserver`, lazy-loads the 85k-entry Discord detectable catalog only when RPC is enabled, and eliminates unnecessary background re-renders.

---

## System Requirements & Quick Launch

### Requirements (Windows 10 / 11 x64)
- **OS**: Windows 10 (1903+) or Windows 11 (64-bit)
- **Runtime**: [.NET 10 Desktop Runtime](https://dotnet.microsoft.com/download/dotnet/10.0) & [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (pre-installed on Windows 11)
- **Optional**: Steam Desktop Client (only required if using Local Steam Attach) & Discord Desktop (for Discord Rich Presence)

### Launch
1. Extract the `UltraSteamManager` release archive to any folder.
2. Run `UltraSteamManager.exe`.
3. Sign in via **Steam Guard QR**, **Credentials**, or **Local Steam Client**.

---

## Security & Disclaimer

- **No credential exfiltration**: All Steam communication goes directly from your PC to official Valve CM servers via `SteamKit2`. No proxy servers, no analytics, no remote telemetry.
- **Use responsibly**: Modifying achievements or stats on Valve Anti-Cheat (VAC) protected multiplayer titles while connected to a VAC-secured server is never recommended. Ultra Steam Manager is provided as freeware for personal Steam library management.

---

## Copyright & Author

**Ultra Steam Manager — Open Beta Version** (100% Freeware · All Rights Reserved).
Crafted by **[@uziii2208](https://github.com/uziii2208)** — [`github.com/uziii2208`](https://github.com/uziii2208).
