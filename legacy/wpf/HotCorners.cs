using System.Windows.Threading;
using static TrayLauncher.Native;

namespace TrayLauncher;

/// <summary>
/// Opens the flyout when the cursor rests in a configured corner of a monitor. Secondary
/// taskbars have no notification area, so this is the trigger on the other displays.
/// </summary>
internal sealed class HotCorners
{
    // Each spot is a strip along the top or bottom edge at that end, not a square in the corner.
    // A side edge that touches another monitor lets the cursor slide past a corner square, but
    // a top or bottom edge with nothing beyond it still stops it.
    private const int ZoneWidth = 40, ZoneHeight = 3; // physical pixels

    public static readonly string[] Corners = { "TopLeft", "TopRight", "BottomLeft", "BottomRight" };

    public sealed record Monitor(RECT Bounds, bool Primary, string Id, string Label);

    private readonly Settings _settings;
    private readonly DispatcherTimer _timer;
    private List<Monitor> _monitors = new();
    private string? _hit;          // "monitor|corner" the cursor is in
    private DateTime _since;
    private bool _armed = true;    // re-armed once the cursor leaves the spot

    /// <summary>Raised with the spot's zone rect; the flyout anchors to it like a tray icon.</summary>
    public event Action<RECT>? Triggered;

    public HotCorners(Settings settings)
    {
        _settings = settings;
        Refresh();
        Migrate();
        Microsoft.Win32.SystemEvents.DisplaySettingsChanged += (_, _) => Refresh();
        _timer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(50) };
        _timer.Tick += Tick;
        _timer.Start();
    }

    /// <summary>Turns the old single "bottom right on other monitors / all monitors" setting into spots.</summary>
    private void Migrate()
    {
        if (_settings.HotSpots != null) return;
        _settings.HotSpots = _settings.HotCorner == "Off" ? new()
            : _monitors.Where(m => !m.Primary || _settings.HotCorner == "All")
                       .Select(m => new HotSpot { Monitor = m.Id, Corner = "BottomRight" }).ToList();
    }

    private void Refresh() => _monitors = Monitors();

    private static readonly Dictionary<string, string> Makers = new(StringComparer.OrdinalIgnoreCase)
    {
        ["PHL"] = "Philips", ["CHD"] = "CHiQ", ["GSM"] = "LG", ["SAM"] = "Samsung", ["DEL"] = "Dell", ["ACR"] = "Acer",
        ["AUS"] = "ASUS", ["BNQ"] = "BenQ", ["HWP"] = "HP", ["LEN"] = "Lenovo", ["AOC"] = "AOC", ["MSI"] = "MSI", ["GBT"] = "Gigabyte",
    };

    /// <summary>Connected monitors with their EDID model code and a readable label.</summary>
    public static List<Monitor> Monitors()
    {
        var list = new List<Monitor>();
        EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr h, IntPtr hdc, ref RECT clip, IntPtr data) =>
        {
            var info = new MONITORINFOEX { cbSize = System.Runtime.InteropServices.Marshal.SizeOf<MONITORINFOEX>() };
            if (!GetMonitorInfoEx(h, ref info)) return true;
            var dd = new DISPLAY_DEVICE { cb = System.Runtime.InteropServices.Marshal.SizeOf<DISPLAY_DEVICE>() };
            // With EDD_GET_DEVICE_INTERFACE_NAME the id looks like \\?\DISPLAY#PHLC154#5&...#{guid}
            string id = EnumDisplayDevices(info.szDevice, 0, ref dd, 1) && dd.DeviceID.Split('#') is { Length: > 1 } parts
                ? parts[1] : info.szDevice;
            bool primary = (info.dwFlags & 1) != 0;
            var b = info.rcMonitor;
            string maker = id.Length >= 3 && Makers.TryGetValue(id[..3], out var mk) ? mk : id;
            string label = $"{maker} {b.Width}×{b.Height}{(primary ? " (main)" : "")}";
            list.Add(new Monitor(b, primary, id, label));
            return true;
        }, IntPtr.Zero);
        return list;
    }

    public static RECT ZoneOf(RECT m, string corner)
    {
        bool top = corner.StartsWith("Top"), left = corner.EndsWith("Left");
        int x = left ? m.Left : m.Right - ZoneWidth;
        int y = top ? m.Top : m.Bottom - ZoneHeight;
        return new RECT { Left = x, Top = y, Right = x + ZoneWidth, Bottom = y + ZoneHeight };
    }

    /// <summary>Zone of a configured spot on a connected monitor, for the --corner test switch.</summary>
    public List<RECT> Zones() =>
        (_settings.HotSpots ?? new()).SelectMany(s => _monitors.Where(m => m.Id == s.Monitor).Select(m => ZoneOf(m.Bounds, s.Corner))).ToList();

    private void Tick(object? sender, EventArgs e)
    {
        var spots = _settings.HotSpots;
        if (spots == null || spots.Count == 0 || !GetCursorPos(out var p)) { _hit = null; return; }

        string? hit = null;
        RECT zone = default, bounds = default;
        foreach (var s in spots)
        {
            foreach (var m in _monitors)
            {
                if (m.Id != s.Monitor) continue;
                var z = ZoneOf(m.Bounds, s.Corner);
                if (!z.Contains(p)) continue;
                hit = m.Id + "|" + s.Corner;
                zone = z;
                bounds = m.Bounds;
                break;
            }
            if (hit != null) break;
        }

        if (hit == null)
        {
            _hit = null;
            _armed = true;
            return;
        }
        if (hit != _hit)
        {
            _hit = hit;
            _since = DateTime.UtcNow;
            _armed = true; // a different spot counts as a fresh visit
            return;
        }
        if (!_armed || (DateTime.UtcNow - _since).TotalMilliseconds < _settings.HotCornerDelayMs) return;

        _armed = false; // one open per visit to the spot
        if (FullscreenOn(bounds)) return;
        Triggered?.Invoke(zone);
    }

    /// <summary>True when the foreground window covers the whole monitor (games, video, presentations).</summary>
    private static unsafe bool FullscreenOn(RECT monitor)
    {
        IntPtr fg = GetForegroundWindow();
        if (fg == IntPtr.Zero || fg == GetShellWindow() || fg == GetDesktopWindow()) return false;
        char* cls = stackalloc char[32];
        string name = new(cls, 0, GetClassName(fg, cls, 32));
        if (name is "WorkerW" or "Progman") return false; // the desktop itself
        if (!GetWindowRect(fg, out var r)) return false;
        return r.Left <= monitor.Left && r.Top <= monitor.Top && r.Right >= monitor.Right && r.Bottom >= monitor.Bottom;
    }
}
