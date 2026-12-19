// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room Frameless Native Windows 11 WebView2 Shell with DWM Rounded Corners, 8-Edge Resize & System Tray

using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;
using UziiiSteamManager.Services;

namespace UziiiSteamManager.Shell;

public sealed class DesktopShellForm : Form, IDesktopWindowHost
{
    private const int WmNcHitTest = 0x0084;
    private const int WmNclButtonDown = 0x00A1;
    private const int HtCaption = 2;
    private const int HtLeft = 10;
    private const int HtRight = 11;
    private const int HtTop = 12;
    private const int HtTopLeft = 13;
    private const int HtTopRight = 14;
    private const int HtBottom = 15;
    private const int HtBottomLeft = 16;
    private const int HtBottomRight = 17;

    private const int WsMinimizeBox = 0x00020000;
    private const int CsDblClks = 0x0008;

    private const int DwmwaUseImmersiveDarkMode = 20;
    private const int DwmwaWindowCornerPreference = 33;
    private const int DwmwcpDoNotRound = 1;
    private const int DwmwcpRound = 2;

    private const int ResizeGripPx = 5;

    [DllImport("user32.dll")]
    private static extern bool ReleaseCapture();

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessage(IntPtr hWnd, int msg, int wParam, int lParam);

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

    [DllImport("psapi.dll")]
    private static extern bool EmptyWorkingSet(IntPtr hProcess);

    private readonly string _serverUrl;
    private readonly StorageService _storage;
    private readonly WindowControlBridge _windowBridge;
    private readonly WebView2 _webView;
    private readonly NotifyIcon _trayIcon;
    private readonly ContextMenuStrip _trayMenu;
    private readonly Icon _appIcon;
    private readonly Icon _trayAppIcon;

    private bool _forceExit;
    private bool _startMinimizedApplied;
    private bool _wasMinimized;

    public DesktopShellForm(
        string serverUrl,
        StorageService storage,
        WindowControlBridge windowBridge)
    {
        _serverUrl = serverUrl;
        _storage = storage;
        _windowBridge = windowBridge;

        Text = "Ultra Steam Manager";
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.CenterScreen;
        Size = new Size(1300, 850);
        MinimumSize = new Size(920, 620);
        BackColor = Color.FromArgb(9, 11, 16);
        Padding = new Padding(ResizeGripPx);
        DoubleBuffered = true;

        (_appIcon, _trayAppIcon) = LoadEmbeddedApplicationIcons();
        Icon = _appIcon;

        _webView = new WebView2
        {
            Dock = DockStyle.Fill,
            DefaultBackgroundColor = Color.FromArgb(255, 9, 11, 16)
        };
        Controls.Add(_webView);

        _trayMenu = BuildTrayContextMenu();
        _trayIcon = new NotifyIcon
        {
            Icon = _trayAppIcon,
            Text = "Ultra Steam Manager",
            ContextMenuStrip = _trayMenu,
            Visible = true
        };
        _trayIcon.DoubleClick += (_, _) => RestoreAndActivateWindow();

        _windowBridge.AttachHost(this);
    }

    protected override CreateParams CreateParams
    {
        get
        {
            var cp = base.CreateParams;
            cp.Style |= WsMinimizeBox;
            cp.ClassStyle |= CsDblClks;
            return cp;
        }
    }

    public bool IsWindowMaximized
    {
        get
        {
            if (InvokeRequired)
                return Invoke(() => WindowState == FormWindowState.Maximized);
            return WindowState == FormWindowState.Maximized;
        }
    }

    public void MinimizeWindow()
    {
        RunOnUiThread(() => WindowState = FormWindowState.Minimized);
    }

    public bool ToggleMaximizeWindow()
    {
        if (InvokeRequired)
            return Invoke(ToggleMaximizeCore);
        return ToggleMaximizeCore();
    }

    private bool ToggleMaximizeCore()
    {
        if (WindowState == FormWindowState.Maximized)
        {
            WindowState = FormWindowState.Normal;
            ApplyShellFrameMetrics();
            return false;
        }

        MaximizedBounds = Screen.FromHandle(Handle).WorkingArea;
        WindowState = FormWindowState.Maximized;
        ApplyShellFrameMetrics();
        return true;
    }

    public void CloseOrHideWindow()
    {
        RunOnUiThread(() =>
        {
            var prefs = _storage.GetPreferences();
            if (prefs.CloseToTray)
            {
                HideToSystemTray();
            }
            else
            {
                ExitApplicationCleanly();
            }
        });
    }

    public void BeginNativeTitleBarDrag()
    {
        if (IsDisposed)
            return;

        BeginInvoke(() =>
        {
            if (IsDisposed)
                return;
            ReleaseCapture();
            SendMessage(Handle, WmNclButtonDown, HtCaption, 0);
        });
    }

    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        ApplyDwmAttributes(roundCorners: WindowState != FormWindowState.Maximized);
    }

    protected override async void OnLoad(EventArgs e)
    {
        base.OnLoad(e);
        MaximizedBounds = Screen.FromHandle(Handle).WorkingArea;

        var prefs = _storage.GetPreferences();
        if (prefs.StartMinimized && !_startMinimizedApplied)
        {
            _startMinimizedApplied = true;
            BeginInvoke(HideToSystemTray);
        }

        await InitializeWebViewAsync();
    }

    protected override void OnResize(EventArgs e)
    {
        base.OnResize(e);
        ApplyShellFrameMetrics();

        if (WindowState == FormWindowState.Minimized)
        {
            if (!_wasMinimized)
            {
                _wasMinimized = true;
                _ = SuspendWebViewMemoryAsync();
            }
        }
        else if (_wasMinimized)
        {
            _wasMinimized = false;
            ResumeWebViewMemory();
        }
    }

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        if (!_forceExit && e.CloseReason == CloseReason.UserClosing)
        {
            var prefs = _storage.GetPreferences();
            if (prefs.CloseToTray)
            {
                e.Cancel = true;
                HideToSystemTray();
                return;
            }
        }

        _windowBridge.DetachHost();
        _trayIcon.Visible = false;
        base.OnFormClosing(e);
    }

    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            _windowBridge.DetachHost();
            _trayIcon.Visible = false;
            _trayIcon.Icon = null;
            _trayIcon.Dispose();
            _trayMenu.Dispose();
            _webView.Dispose();
            _trayAppIcon.Dispose();
            _appIcon.Dispose();
        }

        base.Dispose(disposing);
    }

    protected override void WndProc(ref Message m)
    {
        if (m.Msg == WmNcHitTest && WindowState == FormWindowState.Normal)
        {
            var screenPt = new Point(unchecked((short)(long)m.LParam), unchecked((short)((long)m.LParam >> 16)));
            var clientPt = PointToClient(screenPt);

            var left = clientPt.X < ResizeGripPx;
            var right = clientPt.X >= ClientSize.Width - ResizeGripPx;
            var top = clientPt.Y < ResizeGripPx;
            var bottom = clientPt.Y >= ClientSize.Height - ResizeGripPx;

            if (top && left) { m.Result = (IntPtr)HtTopLeft; return; }
            if (top && right) { m.Result = (IntPtr)HtTopRight; return; }
            if (bottom && left) { m.Result = (IntPtr)HtBottomLeft; return; }
            if (bottom && right) { m.Result = (IntPtr)HtBottomRight; return; }
            if (left) { m.Result = (IntPtr)HtLeft; return; }
            if (right) { m.Result = (IntPtr)HtRight; return; }
            if (top) { m.Result = (IntPtr)HtTop; return; }
            if (bottom) { m.Result = (IntPtr)HtBottom; return; }
        }

        base.WndProc(ref m);
    }

    private async Task InitializeWebViewAsync()
    {
        try
        {
            var userDataDir = System.IO.Path.Combine(_storage.RootDirectory, "WebView2RuntimeData");
            Directory.CreateDirectory(userDataDir);

            var envOptions = new CoreWebView2EnvironmentOptions(
                "--disable-features=msSmartScreenProtection,Translate,OptimizationHints,MediaRouter,SpareRendererForSitePerProcess,BackForwardCache --renderer-process-limit=2 --process-per-site --disk-cache-size=33554432 --media-cache-size=8388608");
            var env = await CoreWebView2Environment.CreateAsync(null, userDataDir, envOptions);
            await _webView.EnsureCoreWebView2Async(env);

            var core = _webView.CoreWebView2;
            core.Settings.IsStatusBarEnabled = false;
            core.Settings.AreDefaultContextMenusEnabled = false;
            core.Settings.IsZoomControlEnabled = false;

            core.NewWindowRequested += (_, args) =>
            {
                var targetUri = args.Uri;
                if (!string.IsNullOrWhiteSpace(targetUri) &&
                    (targetUri.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
                     targetUri.StartsWith("https://", StringComparison.OrdinalIgnoreCase)) &&
                    !IsLocalAppHostUri(targetUri))
                {
                    args.Handled = true;
                    try
                    {
                        Process.Start(new ProcessStartInfo(targetUri) { UseShellExecute = true });
                    }
                    catch
                    {
                        // Ignore external shell launch errors
                    }
                }
            };

            await core.AddScriptToExecuteOnDocumentCreatedAsync("window.__UZIII_DESKTOP__ = true;");

            core.WebMessageReceived += (_, args) =>
            {
                var cmd = args.TryGetWebMessageAsString();
                switch (cmd)
                {
                    case "drag":
                        BeginNativeTitleBarDrag();
                        break;
                    case "minimize":
                        MinimizeWindow();
                        break;
                    case "maximize":
                        ToggleMaximizeWindow();
                        break;
                    case "close":
                        CloseOrHideWindow();
                        break;
                }
            };

            core.Navigate(_serverUrl);
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                this,
                $"Không thể khởi tạo Microsoft Edge WebView2 Runtime:\n{ex.Message}",
                "Ultra Steam Manager",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
        }
    }

    private ContextMenuStrip BuildTrayContextMenu()
    {
        var menu = new ContextMenuStrip
        {
            BackColor = Color.FromArgb(17, 21, 30),
            ForeColor = Color.FromArgb(236, 242, 255),
            ShowImageMargin = false
        };

        var openItem = new ToolStripMenuItem("Mở Ultra Steam Manager");
        openItem.Click += (_, _) => RestoreAndActivateWindow();

        var resetItem = new ToolStripMenuItem("Đặt lại vị trí cửa sổ");
        resetItem.Click += (_, _) => ResetWindowBounds();

        var exitItem = new ToolStripMenuItem("Thoát");
        exitItem.Click += (_, _) => ExitApplicationCleanly();

        menu.Items.Add(openItem);
        menu.Items.Add(resetItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(exitItem);
        return menu;
    }

    private void RestoreAndActivateWindow()
    {
        RunOnUiThread(() =>
        {
            ShowInTaskbar = true;
            if (!Visible)
                Show();
            if (WindowState == FormWindowState.Minimized)
                WindowState = FormWindowState.Normal;

            _wasMinimized = false;
            ResumeWebViewMemory();
            Activate();
            BringToFront();
        });
    }

    private void ResetWindowBounds()
    {
        RunOnUiThread(() =>
        {
            ShowInTaskbar = true;
            if (!Visible)
                Show();

            WindowState = FormWindowState.Normal;
            _wasMinimized = false;
            ResumeWebViewMemory();
            Size = new Size(1300, 850);
            var area = Screen.PrimaryScreen?.WorkingArea ?? new Rectangle(0, 0, 1920, 1080);
            Location = new Point(
                area.Left + Math.Max(0, (area.Width - Width) / 2),
                area.Top + Math.Max(0, (area.Height - Height) / 2));

            ApplyShellFrameMetrics();
            Activate();
            BringToFront();
        });
    }

    private void HideToSystemTray()
    {
        ShowInTaskbar = false;
        Hide();
        _ = SuspendWebViewMemoryAsync();
    }

    private void ExitApplicationCleanly()
    {
        _forceExit = true;
        _trayIcon.Visible = false;
        Close();
        Application.Exit();
    }

    private void ApplyShellFrameMetrics()
    {
        var isMax = WindowState == FormWindowState.Maximized;
        var targetPad = isMax ? 0 : ResizeGripPx;
        if (Padding.All != targetPad)
        {
            Padding = new Padding(targetPad);
        }

        if (IsHandleCreated)
        {
            ApplyDwmAttributes(roundCorners: !isMax);
        }
    }

    private void ApplyDwmAttributes(bool roundCorners)
    {
        try
        {
            var dark = 1;
            _ = DwmSetWindowAttribute(Handle, DwmwaUseImmersiveDarkMode, ref dark, sizeof(int));

            var cornerPref = roundCorners ? DwmwcpRound : DwmwcpDoNotRound;
            _ = DwmSetWindowAttribute(Handle, DwmwaWindowCornerPreference, ref cornerPref, sizeof(int));
        }
        catch
        {
            // Older Windows 10 builds safely ignore DWMWA_WINDOW_CORNER_PREFERENCE
        }
    }

    private void RunOnUiThread(Action action)
    {
        if (IsDisposed)
            return;

        if (InvokeRequired)
            BeginInvoke(action);
        else
            action();
    }

    private async Task SuspendWebViewMemoryAsync()
    {
        if (IsDisposed)
            return;

        if (_webView?.CoreWebView2 is not null)
        {
            _webView.CoreWebView2.MemoryUsageTargetLevel = CoreWebView2MemoryUsageTargetLevel.Low;
            _webView.Visible = false;
            try
            {
                await _webView.CoreWebView2.TrySuspendAsync();
            }
            catch
            {
                // Ignore if WebView2 cannot suspend during active navigation
            }

            if (!IsDisposed && Visible && WindowState != FormWindowState.Minimized)
            {
                ResumeWebViewMemory();
                return;
            }
        }

        try
        {
            GC.Collect(1, GCCollectionMode.Optimized, false);
            using var proc = Process.GetCurrentProcess();
            _ = EmptyWorkingSet(proc.Handle);
        }
        catch
        {
            // Best-effort working-set trim
        }
    }

    private void ResumeWebViewMemory()
    {
        if (IsDisposed || _webView is null || _webView.IsDisposed)
            return;

        _webView.Visible = true;
        if (_webView.CoreWebView2 is not null)
        {
            try
            {
                _webView.CoreWebView2.Resume();
            }
            catch
            {
                // Ignore if not currently suspended
            }

            _webView.CoreWebView2.MemoryUsageTargetLevel = CoreWebView2MemoryUsageTargetLevel.Normal;
        }
    }

    private bool IsLocalAppHostUri(string candidateUri)
    {
        if (candidateUri.StartsWith(_serverUrl, StringComparison.OrdinalIgnoreCase))
            return true;

        if (Uri.TryCreate(_serverUrl, UriKind.Absolute, out var appUri) &&
            Uri.TryCreate(candidateUri, UriKind.Absolute, out var targetUri))
        {
            return targetUri.IsLoopback && targetUri.Port == appUri.Port;
        }

        return false;
    }

    private static (Icon AppIcon, Icon TrayIcon) LoadEmbeddedApplicationIcons()
    {
        var assembly = typeof(DesktopShellForm).Assembly;
        Icon? appIcon = null;
        Icon? trayIcon = null;

        using (var stream = assembly.GetManifestResourceStream("UziiiSteamManager.app.ico"))
        {
            if (stream is not null)
            {
                appIcon = new Icon(stream, new Size(64, 64));
            }
        }

        using (var trayStream = assembly.GetManifestResourceStream("UziiiSteamManager.app.ico"))
        {
            if (trayStream is not null)
            {
                trayIcon = new Icon(trayStream, SystemInformation.SmallIconSize);
            }
        }

        appIcon ??= Icon.ExtractAssociatedIcon(Application.ExecutablePath)
                    ?? (Icon)SystemIcons.Application.Clone();
        trayIcon ??= Icon.ExtractAssociatedIcon(Application.ExecutablePath)
                     ?? (Icon)SystemIcons.Application.Clone();

        return (appIcon, trayIcon);
    }
}
