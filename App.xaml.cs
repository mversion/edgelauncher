using System.IO;
using System.Windows;
using System.Windows.Controls.Primitives;

namespace TrayLauncher;

public partial class App : Application
{
    private Mutex? _single;
    private TrayIcon? _tray;
    private FlyoutWindow? _flyout;
    private HotCorners? _corners;

    protected override void OnStartup(StartupEventArgs e)
    {
        // --data <folder> runs a separate copy on other tiles (demo, screenshots) beside the real one.
        int di = Array.IndexOf(e.Args, "--data");
        string suffix = "";
        if (di >= 0 && di + 1 < e.Args.Length)
        {
            LauncherConfig.FolderOverride = Path.GetFullPath(e.Args[di + 1]);
            suffix = "." + Convert.ToHexString(System.Security.Cryptography.SHA1.HashData(
                System.Text.Encoding.UTF8.GetBytes(LauncherConfig.FolderOverride.ToLowerInvariant())))[..8];
        }

        _single = new Mutex(true, $@"Local\TrayLauncher.SingleInstance{suffix}", out bool first);
        var quitSignal = new EventWaitHandle(false, EventResetMode.AutoReset, $@"Local\TrayLauncher.Quit{suffix}");
        var openSignal = new EventWaitHandle(false, EventResetMode.AutoReset, $@"Local\TrayLauncher.Open{suffix}");
        if (!first && e.Args.Contains("--quit"))
        {
            quitSignal.Set(); // the installer uses this to close the running copy
            Shutdown();
            return;
        }
        if (!first)
        {
            // A copy that is just closing (an update or reinstall) lets go within a moment;
            // otherwise it stays, and opening it is what launching again should do.
            try { first = _single.WaitOne(2500); }
            catch (AbandonedMutexException) { first = true; }
            if (!first)
            {
                openSignal.Set();
                Shutdown();
                return;
            }
        }
        if (e.Args.Contains("--quit"))
        {
            Shutdown();
            return;
        }
        base.OnStartup(e);
        DispatcherUnhandledException += (_, ex) =>
        {
            File.AppendAllText(Path.Combine(LauncherConfig.Folder, "error.log"), $"{DateTime.Now:s} {ex.Exception}\n\n");
            ex.Handled = true;
        };
        Directory.CreateDirectory(LauncherConfig.Folder);

        var cfg = LauncherConfig.Load();
        if (LauncherConfig.FolderOverride == null && cfg.Settings.StartWithWindows is { } wanted)
        {
            // An installed copy also repoints the entry, which may still name an older build folder.
            if (TrayLauncher.Startup.Enabled != wanted || (wanted && Updater.IsInstalled && !TrayLauncher.Startup.PointsHere))
                TrayLauncher.Startup.Enabled = wanted;
        }
        HomeAssistant.Configure(cfg.Settings.HomeAssistantCredential);
        cfg.Save();
        File.AppendAllText(Path.Combine(LauncherConfig.Folder, "startup.log"),
            $"{DateTime.Now:s} started from {Environment.ProcessPath}; {cfg.Groups.Sum(g => g.Items.Count)} items, " +
            $"{cfg.Settings.HotSpots?.Count ?? 0} hot corners, style {cfg.Settings.Style}, run key {(TrayLauncher.Startup.Enabled ? "on" : "off")}\n");

        string icon = Path.Combine(AppContext.BaseDirectory, "Assets", "app.ico");
        var iconGuid = suffix == "" ? TrayIcon.DefaultGuid : new Guid(System.Security.Cryptography.MD5.HashData(System.Text.Encoding.UTF8.GetBytes(suffix)));
        _tray = new TrayIcon(icon, "TrayLauncher", iconGuid, showTip: !cfg.Settings.OpenOnTrayHover);
        _flyout = new FlyoutWindow(cfg, _tray.GetRect);
        _flyout.TrayHoverChanged += on => _tray.SetShowTip(!on);

        // Hover opening is optional (off by default); a click always opens.
        _tray.HoverStart += () => { if (cfg.Settings.OpenOnTrayHover) _flyout.Open(sticky: false); };
        _tray.Click += () => _flyout.Toggle();

        WaitFor(quitSignal, () => Shutdown());
        WaitFor(openSignal, () => _flyout.Open(sticky: true));
        StartUpdateChecks();
        _tray.RightClick += () =>
        {
            Native.SetForegroundWindow(_tray.Handle);
            var m = _flyout.BuildMainMenu();
            m.Placement = PlacementMode.MousePoint;
            m.IsOpen = true;
        };

        // Read Home Assistant tiles once now, so the first open already shows their state.
        var flyout = _flyout;
        _ = Dispatcher.InvokeAsync(async () =>
        {
            await flyout.RefreshHomeAssistantAsync();
            var states = cfg.Groups.SelectMany(g => g.Items).Where(i => i.Kind == ItemKind.HomeAssistant)
                .Select(i => $"{i.Target}={i.HaState}").ToList();
            if (states.Count > 0)
                File.AppendAllText(Path.Combine(LauncherConfig.Folder, "startup.log"), $"{DateTime.Now:s} Home Assistant: {string.Join(", ", states)}\n");
        });

        _corners = new HotCorners(cfg.Settings);
        _corners.Triggered += corner => _flyout.OpenAtCorner(corner);
        cfg.Save(); // keeps any hot-spot migration

        int ti = Array.IndexOf(e.Args, "--theme"), si = Array.IndexOf(e.Args, "--style");
        if (ti >= 0 && ti + 1 < e.Args.Length) _flyout.ThemeOverride = e.Args[ti + 1];
        if (si >= 0 && si + 1 < e.Args.Length) _flyout.StyleOverride = e.Args[si + 1];
        if (ti >= 0 || si >= 0) _flyout.ApplyTheme();
        if (e.Args.Contains("--open")) _flyout.OpenPinned();
        int ci = Array.IndexOf(e.Args, "--corner");
        if (ci >= 0 && ci + 1 < e.Args.Length && int.TryParse(e.Args[ci + 1], out int n)
            && _corners.Zones() is { } corners && n < corners.Count)
        {
            _flyout.OpenAtCorner(corners[n]);
            _flyout.KeepOpen();
        }
        if (e.Args.Contains("--import")) _flyout.ImportStreamDeck();
        if (e.Args.Contains("--menu")) _flyout.Dispatcher.BeginInvoke(_flyout.OpenMoreMenu, System.Windows.Threading.DispatcherPriority.ApplicationIdle);
        int mi = Array.IndexOf(e.Args, "--tilemenu");
        if (mi >= 0 && mi + 1 < e.Args.Length)
        {
            string name = e.Args[mi + 1];
            // after the open animation, once the tiles are laid out and shown
            _ = Task.Delay(800).ContinueWith(_ => _flyout.Dispatcher.Invoke(() => _flyout.OpenTileMenu(name)));
        }
        RunFromArgs(cfg, e.Args);
        int bi = Array.IndexOf(e.Args, "--bench");
        if (bi >= 0 && bi + 1 < e.Args.Length && int.TryParse(e.Args[bi + 1], out int runs)) Bench(runs);
        int ji = Array.IndexOf(e.Args, "--dump-jumplist");
        if (ji >= 0 && ji + 1 < e.Args.Length
            && cfg.Groups.SelectMany(g => g.Items).FirstOrDefault(x => x.Name.Equals(e.Args[ji + 1], StringComparison.OrdinalIgnoreCase)) is { } jitem)
        {
            var lines = JumpLists.For(jitem).SelectMany(c => new[] { $"[{c.Name ?? "Tasks"}]" }
                .Concat(c.Entries.Select(x => $"  {x.Title} | {x.Path} | {x.Arguments}")));
            File.WriteAllLines(Path.Combine(LauncherConfig.Folder, "jumplist-dump.txt"), lines);
        }
    }

    /// <summary>
    /// --bench N: opens the flyout at the first hot corner N times and logs open-to-visible times
    /// (bench.log in the data folder), the same measure the Tauri prototype logs. Then exits.
    /// </summary>
    private async void Bench(int runs)
    {
        await Task.Delay(1500);
        var zone = _corners!.Zones().FirstOrDefault();
        for (int i = 0; i < runs; i++)
        {
            _flyout!.OpenAtCorner(zone);
            _flyout.KeepOpen();
            await Task.Delay(1200);
            _flyout.CloseFlyout(instant: true);
            await Task.Delay(700);
        }
        var t = _flyout!.OpenTimings.OrderBy(x => x).ToList();
        if (t.Count > 0)
            File.AppendAllText(Path.Combine(LauncherConfig.Folder, "bench.log"),
                $"{DateTime.Now:s} bench {t.Count} opens: min {t[0]:F1} median {t[t.Count / 2]:F1} max {t[^1]:F1} avg {t.Average():F1} ms (open to visible)\n");
        Shutdown();
    }

    /// <summary>Runs <paramref name="act"/> on the UI thread each time another copy sets the signal.</summary>
    private void WaitFor(EventWaitHandle signal, Action act)
    {
        var thread = new Thread(() =>
        {
            while (true)
            {
                signal.WaitOne();
                Dispatcher.BeginInvoke(act);
            }
        }) { IsBackground = true };
        thread.Start();
    }

    /// <summary>A minute after start, then daily: is there a newer release on GitHub?</summary>
    private async void StartUpdateChecks()
    {
        if (LauncherConfig.FolderOverride != null) return;
        await Task.Delay(TimeSpan.FromMinutes(1));
        while (true)
        {
            var update = await Updater.CheckAsync();
            if (update != null)
            {
                _flyout!.AvailableUpdate = update;
                _tray!.SetTip($"TrayLauncher: version {update.Version.ToString(3)} is ready");
            }
            await Task.Delay(TimeSpan.FromHours(24));
        }
    }

    /// <summary>--run "Name" (repeatable) runs items at startup, in order, each after the last has placed its window.</summary>
    private static async void RunFromArgs(LauncherConfig cfg, string[] args)
    {
        for (int i = 0; i < args.Length - 1; i++)
        {
            if (args[i] != "--run") continue;
            var item = cfg.Groups.SelectMany(g => g.Items).FirstOrDefault(x => x.Name.Equals(args[i + 1], StringComparison.OrdinalIgnoreCase));
            if (item != null) await ActionRunner.RunAsync(item, IntPtr.Zero);
        }
    }

    protected override void OnExit(ExitEventArgs e)
    {
        _tray?.Dispose();
        _single?.Dispose();
        base.OnExit(e);
    }
}
