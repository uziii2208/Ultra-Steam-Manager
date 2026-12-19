// Copyright (c) 2026 @uziii2208 — MIT License
// Thread-safe bridge between ASP.NET Core /api/window/* endpoints and WinForms DesktopShellForm

using UziiiSteamManager.Models;

namespace UziiiSteamManager.Services;

public interface IDesktopWindowHost
{
    bool IsWindowMaximized { get; }
    void MinimizeWindow();
    bool ToggleMaximizeWindow();
    void CloseOrHideWindow();
    void BeginNativeTitleBarDrag();
}

public sealed class WindowControlBridge
{
    private IDesktopWindowHost? _host;

    public bool IsDesktopMode => _host is not null;

    public void AttachHost(IDesktopWindowHost host)
    {
        _host = host;
    }

    public void DetachHost()
    {
        _host = null;
    }

    public WindowStateResponse GetState() =>
        new(IsDesktop: _host is not null, IsMaximized: _host?.IsWindowMaximized ?? false);

    public void Minimize() => _host?.MinimizeWindow();

    public WindowMaximizeResponse ToggleMaximize()
    {
        var isMax = _host?.ToggleMaximizeWindow() ?? false;
        return new WindowMaximizeResponse(isMax);
    }

    public void Close() => _host?.CloseOrHideWindow();

    public void Drag() => _host?.BeginNativeTitleBarDrag();
}
