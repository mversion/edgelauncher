using System.IO;
using static TrayLauncher.Native;

namespace TrayLauncher;

/// <summary>
/// Saves and restores where an item's window sits. The launcher moves the window itself rather
/// than relying on app switches, because apps that share a process (two Chrome --app windows
/// through one portable wrapper) apply whichever position their process started with.
/// </summary>
internal static class WindowPlacer
{
    public sealed record Win(IntPtr Handle, string Title, string? ExePath, RECT Rect);

    /// <summary>Visible, titled, uncloaked top-level app windows, excluding tool windows and our own.</summary>
    public static unsafe List<Win> TopLevel()
    {
        var list = new List<Win>();
        uint self = (uint)Environment.ProcessId;
        var exeCache = new Dictionary<uint, string?>();
        EnumWindows((h, _) =>
        {
            if (!IsWindowVisible(h)) return true;
            if ((GetWindowLong(h, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) != 0) return true;
            if (DwmGetWindowAttribute(h, DWMWA_CLOAKED, out int cloaked, 4) == 0 && cloaked != 0) return true;
            GetWindowThreadProcessId(h, out uint pid);
            if (pid == self) return true;
            char* buf = stackalloc char[256];
            int n = GetWindowText(h, buf, 256);
            if (n == 0 || !GetWindowRect(h, out var r) || r.Width < 100 || r.Height < 60) return true;
            if (!exeCache.TryGetValue(pid, out var exe)) exeCache[pid] = exe = ExePath(pid);
            list.Add(new Win(h, new string(buf, 0, n), exe, r));
            return true;
        }, IntPtr.Zero);
        return list;
    }

    private static unsafe string? ExePath(uint pid)
    {
        IntPtr h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
        if (h == IntPtr.Zero) return null;
        try
        {
            char* buf = stackalloc char[1024];
            int size = 1024;
            return QueryFullProcessImageName(h, 0, buf, ref size) ? new string(buf, 0, size) : null;
        }
        finally { CloseHandle(h); }
    }

    /// <summary>
    /// Folder whose programs count as "this item's" windows: the target exe's own folder. For a
    /// portable wrapper like GoogleChromePortable.exe that covers the real chrome.exe beneath it.
    /// </summary>
    private static string? AppFolder(LauncherItem item)
    {
        if (item.Kind != ItemKind.App) return null;
        string path = IconLoader.ResolvePath(item.Target);
        if (!path.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) || !File.Exists(path)) return null;
        return Path.GetDirectoryName(path)?.TrimEnd('\\') + "\\";
    }

    private static bool BelongsTo(Win w, string? folder) =>
        folder != null && w.ExePath != null && w.ExePath.StartsWith(folder, StringComparison.OrdinalIgnoreCase);

    /// <summary>Open windows that could be this item's, for the "save position" menu.</summary>
    public static List<Win> CandidatesFor(LauncherItem item)
    {
        string? folder = AppFolder(item);
        var all = TopLevel();
        var mine = all.Where(w => BelongsTo(w, folder)).ToList();
        if (mine.Count == 0 && item.Placement?.Title is { } t) mine = all.Where(w => w.Title == t).ToList();
        return mine;
    }

    public static WindowPlacement Capture(Win w) =>
        new() { X = w.Rect.Left, Y = w.Rect.Top, Width = w.Rect.Width, Height = w.Rect.Height, Title = w.Title };

    public static HashSet<IntPtr> Snapshot() => TopLevel().Select(w => w.Handle).ToHashSet();

    /// <summary>Waits for a window that wasn't open before the launch and moves it into place.</summary>
    public static async Task PlaceNewWindowAsync(LauncherItem item, HashSet<IntPtr> before)
    {
        if (item.Placement is not { } p) return;
        string? folder = AppFolder(item);
        var deadline = DateTime.UtcNow.AddSeconds(15);
        while (DateTime.UtcNow < deadline)
        {
            var win = TopLevel().FirstOrDefault(w => !before.Contains(w.Handle) && (BelongsTo(w, folder) || w.Title == p.Title));
            if (win != null)
            {
                Move(win.Handle, p);
                // A move across monitors with different scaling makes the app rescale itself
                // on arrival, so set the size once more after it has settled.
                await Task.Delay(400);
                Move(win.Handle, p);
                return;
            }
            await Task.Delay(100);
        }
    }

    private static void Move(IntPtr h, WindowPlacement p)
    {
        if (IsZoomed(h) || IsIconic(h)) ShowWindow(h, 9); // SW_RESTORE
        SetWindowPos(h, IntPtr.Zero, p.X, p.Y, p.Width, p.Height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
