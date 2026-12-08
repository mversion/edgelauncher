using System.Windows.Interop;
using static TrayLauncher.Native;

namespace TrayLauncher;

/// <summary>
/// Notification-area icon using NOTIFYICON_VERSION_4 so the shell reports hover
/// (NIN_POPUPOPEN / NIN_POPUPCLOSE) instead of showing a plain tooltip.
/// </summary>
internal sealed class TrayIcon : IDisposable
{
    private const int CallbackMessage = WM_USER + 0x100;
    public static readonly Guid DefaultGuid = new("6b0f3c3e-2f5d-4b8e-9a51-1c7f0d2a9e41");
    private readonly Guid IconGuid;

    private readonly HwndSource _source;
    private readonly int _taskbarCreated;
    private IntPtr _hIcon;

    public event Action? HoverStart;
    public event Action? HoverEnd;
    public event Action? Click;
    public event Action? RightClick;

    public IntPtr Handle => _source.Handle;

    /// <param name="guid">Identifies the icon to the shell; a second copy (--data) needs its own.</param>
    public TrayIcon(string iconPath, string tip, Guid guid, bool showTip)
    {
        IconGuid = guid;
        _showTip = showTip;
        _source = new HwndSource(new HwndSourceParameters("TrayLauncherMsg") { Width = 0, Height = 0, WindowStyle = 0 });
        _source.AddHook(WndProc);
        _taskbarCreated = RegisterWindowMessage("TaskbarCreated");

        int size = GetSystemMetrics(49); // SM_CXSMICON, already DPI-scaled for a per-monitor-aware process
        _hIcon = LoadImage(IntPtr.Zero, iconPath, IMAGE_ICON, size, size, LR_LOADFROMFILE);
        _tip = tip;
        Add();
    }

    private string _tip;

    /// <summary>Changes the hover text (e.g. to say an update is ready).</summary>
    public void SetTip(string tip)
    {
        _tip = tip;
        var d = Data(NIF_TIP);
        Shell_NotifyIcon(NIM_MODIFY, ref d);
    }

    // With NOTIFYICON_VERSION_4, NIF_SHOWTIP brings back the standard tooltip, and the shell
    // then stops sending hover (NIN_POPUPOPEN) messages; so it is on only when hover isn't used.
    private bool _showTip;

    /// <summary>True: plain tooltip on hover. False: hover messages instead (hover opens the flyout).</summary>
    public void SetShowTip(bool show)
    {
        _showTip = show;
        var d = Data(NIF_TIP);
        Shell_NotifyIcon(NIM_MODIFY, ref d);
    }

    private NOTIFYICONDATA Data(int flags) => new()
    {
        cbSize = System.Runtime.InteropServices.Marshal.SizeOf<NOTIFYICONDATA>(),
        hWnd = _source.Handle,
        uFlags = flags | NIF_GUID | (_showTip ? NIF_SHOWTIP : 0),
        guidItem = IconGuid,
        uCallbackMessage = CallbackMessage,
        hIcon = _hIcon,
        szTip = _tip,
        szInfo = "",
        szInfoTitle = "",
    };

    private void Add()
    {
        // A GUID icon left behind by a crashed run blocks NIM_ADD, so clear it first.
        var stale = Data(0);
        Shell_NotifyIcon(NIM_DELETE, ref stale);

        // Without NIF_SHOWTIP (see _showTip) version 4 makes the shell send hover messages.
        var d = Data(NIF_MESSAGE | NIF_ICON | NIF_TIP);
        Shell_NotifyIcon(NIM_ADD, ref d);
        d.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIcon(NIM_SETVERSION, ref d);
    }

    /// <summary>Icon bounds in physical screen pixels, or null when it sits in the hidden overflow.</summary>
    public RECT? GetRect()
    {
        var id = new NOTIFYICONIDENTIFIER
        {
            cbSize = System.Runtime.InteropServices.Marshal.SizeOf<NOTIFYICONIDENTIFIER>(),
            hWnd = _source.Handle,
            guidItem = IconGuid,
        };
        return Shell_NotifyIconGetRect(ref id, out var r) == 0 ? r : null;
    }

    private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == _taskbarCreated)
        {
            Add(); // explorer restarted
            return IntPtr.Zero;
        }
        if (msg != CallbackMessage) return IntPtr.Zero;

        switch ((int)(lParam.ToInt64() & 0xFFFF))
        {
            case NIN_POPUPOPEN: HoverStart?.Invoke(); break;
            case NIN_POPUPCLOSE: HoverEnd?.Invoke(); break;
            case NIN_SELECT:
            case NIN_KEYSELECT: Click?.Invoke(); break;
            case WM_CONTEXTMENU: RightClick?.Invoke(); break;
        }
        handled = true;
        return IntPtr.Zero;
    }

    public void Dispose()
    {
        var d = Data(0);
        Shell_NotifyIcon(NIM_DELETE, ref d);
        if (_hIcon != IntPtr.Zero) DestroyIcon(_hIcon);
        _source.Dispose();
    }
}
