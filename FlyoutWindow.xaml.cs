using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using Microsoft.Win32;
using static TrayLauncher.Native;

namespace TrayLauncher;

public sealed class NotNullConverter : IValueConverter
{
    public static readonly NotNullConverter Instance = new();
    public object Convert(object? v, Type t, object? p, CultureInfo c) => v != null;
    public object ConvertBack(object? v, Type t, object? p, CultureInfo c) => throw new NotSupportedException();
}

public partial class FlyoutWindow : Window
{
    private const string DragFormat = "TrayLauncher.Item";
    private const double TileSize = 76;

    public static readonly DependencyProperty ColumnsProperty =
        DependencyProperty.Register(nameof(Columns), typeof(int), typeof(FlyoutWindow), new PropertyMetadata(5));
    public static readonly DependencyProperty ShowLabelsProperty =
        DependencyProperty.Register(nameof(ShowLabels), typeof(bool), typeof(FlyoutWindow), new PropertyMetadata(true));
    public int Columns { get => (int)GetValue(ColumnsProperty); set => SetValue(ColumnsProperty, value); }
    public bool ShowLabels { get => (bool)GetValue(ShowLabelsProperty); set => SetValue(ShowLabelsProperty, value); }

    private readonly LauncherConfig _cfg;
    private readonly Func<RECT?> _iconRect;
    private readonly DispatcherTimer _poll;
    private IntPtr _hwnd, _prevForeground;
    private bool _open, _sticky, _keepOpen, _dragging, _dropped, _closing;
    private int _menus;
    private DateTime? _outsideSince;
    private int _anchorBottom = int.MinValue, _anchorTop = int.MinValue;

    // drag state
    private LauncherItem? _pressItem;
    private Point _pressPoint;
    private LauncherGroup? _dragOrigin;
    private int _dragOriginIndex;
    private POINT? _lastLiveMove;
    private int _openGeneration;
    /// <summary>Hot-corner zone the flyout was opened from; null when anchored to the tray icon.</summary>
    private RECT? _cornerAnchor;

    private RECT? Anchor => _cornerAnchor ?? _iconRect();

    internal FlyoutWindow(LauncherConfig cfg, Func<RECT?> iconRect)
    {
        _cfg = cfg;
        _iconRect = iconRect;
        InitializeComponent();
        GroupList.ItemsSource = _cfg.Groups;
        ApplySettings();

        _poll = new DispatcherTimer(DispatcherPriority.Input) { Interval = TimeSpan.FromMilliseconds(60) };
        _poll.Tick += Poll_Tick;

        SourceInitialized += (_, _) => InitNative();
        Activated += (_, _) => { if (_open) _sticky = true; };
        Deactivated += (_, _) => { if (_open && _sticky && !_keepOpen && !_dragging && _menus == 0) CloseFlyout(); };
        PreviewKeyDown += (_, e) => { if (e.Key == Key.Escape) { CloseFlyout(); e.Handled = true; } };
        PreviewDragOver += AutoScroll;
        SystemEvents.UserPreferenceChanged += (_, e) =>
        {
            if (e.Category is UserPreferenceCategory.General or UserPreferenceCategory.Color or UserPreferenceCategory.VisualStyle)
                Dispatcher.BeginInvoke(ApplyTheme);
        };
    }

    public bool IsOpen => _open;

    // ---------------------------------------------------------------- native setup / theme
    private void InitNative()
    {
        _hwnd = new WindowInteropHelper(this).Handle;
        int ex = GetWindowLong(_hwnd, GWL_EXSTYLE);
        SetWindowLong(_hwnd, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW) & ~WS_EX_APPWINDOW); // keep out of Alt+Tab
        var source = HwndSource.FromHwnd(_hwnd)!;
        source.CompositionTarget.BackgroundColor = Colors.Transparent;
        source.AddHook(WndProc);
        int round = DWMWCP_ROUND;
        DwmSetWindowAttribute(_hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ref round, 4);
        ApplyTheme();
    }

    public void ApplySettings()
    {
        Columns = Math.Clamp(_cfg.Settings.Columns, 3, 10);
        ShowLabels = _cfg.Settings.ShowLabels;
        Width = Columns * TileSize + 24 + 12; // padding + room for the scrollbar
        ApplyTheme();
    }

    private static bool SystemIsDark()
    {
        using var k = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        return k?.GetValue("AppsUseLightTheme") is int v && v == 0;
    }

    private static bool TransparencyEnabled()
    {
        using var k = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        return k?.GetValue("EnableTransparency") is not int v || v != 0;
    }

    /// <summary>Accent palette from Settings > Personalisation > Colours (light2 for dark mode, dark1 for light mode).</summary>
    private static Color Accent(bool dark)
    {
        using var k = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
        if (k?.GetValue("AccentPalette") is byte[] p && p.Length >= 32)
        {
            int i = dark ? 1 : 4;
            return Color.FromRgb(p[i * 4], p[i * 4 + 1], p[i * 4 + 2]);
        }
        return dark ? Color.FromRgb(0x99, 0xEB, 0xFF) : Color.FromRgb(0x00, 0x5F, 0xB8);
    }

    /// <summary>Overrides the saved theme without saving it (the --theme test switch).</summary>
    public string? ThemeOverride { get; set; }

    /// <summary>Overrides the saved style without saving it (the --style test switch).</summary>
    public string? StyleOverride { get; set; }

    private Theme CurrentTheme => Theme.Find(ThemeOverride ?? _cfg.Settings.Theme);
    private LookStyle CurrentStyle => LookStyle.Find(StyleOverride ?? _cfg.Settings.Style);

    public bool IsDark => CurrentTheme.IsDark ?? SystemIsDark();

    /// <summary>Applies the colour theme and the style together; each affects the other's brushes.</summary>
    public void ApplyTheme()
    {
        var theme = CurrentTheme;
        var style = CurrentStyle;
        bool dark = IsDark;
        bool acrylic = _cfg.Settings.Acrylic && TransparencyEnabled();
        Brush B(byte a, byte r, byte g, byte b) { var br = new SolidColorBrush(Color.FromArgb(a, r, g, b)); br.Freeze(); return br; }
        Brush W(byte a) => dark ? B(a, 255, 255, 255) : B(a, 0, 0, 0); // a wash toward the text colour
        var accent = theme.Accent ?? Accent(dark);
        Brush A(byte a) => B(a, accent.R, accent.G, accent.B);

        Resources["TextPrimary"] = dark ? B(255, 255, 255, 255) : B(0xF0, 0, 0, 0);
        Resources["TextSecondary"] = dark ? B(0xC5, 255, 255, 255) : B(0xC0, 0, 0, 0);
        Resources["TextTertiary"] = dark ? B(0x87, 255, 255, 255) : B(0x8C, 0, 0, 0);
        Resources["TilePressed"] = W(0x0A);
        Resources["FieldBg"] = dark ? B(0x14, 255, 255, 255) : B(0xB3, 255, 255, 255);
        Resources["Stroke"] = dark ? B(0x24, 255, 255, 255) : B(0x29, 0, 0, 0);
        Resources["AccentBrush"] = new SolidColorBrush(accent);
        Resources["AccentText"] = new SolidColorBrush(accent);
        Resources["DropBar"] = new SolidColorBrush(accent);

        // Shape: corners, tile fill and outline, glyph tile, window edge.
        FontFamily = new FontFamily(style.Font);
        Resources["TileRadius"] = new CornerRadius(style.TileRadius);
        Resources["GlyphRadius"] = new CornerRadius(style.GlyphRadius);
        Resources["DashVisibility"] = style.Name == "Mono" ? Visibility.Visible : Visibility.Collapsed;
        Resources["TileBorderThickness"] = new Thickness(style.Name == "Glass" ? 1 : 0);
        Resources["RootBorderThickness"] = new Thickness(style.Name is "Glass" or "Mono" ? 1 : 0);
        Brush transparent = Brushes.Transparent;
        (Resources["TileRestBg"], Resources["TileHover"], Resources["TileRestBorder"], Resources["GlyphBg"], Resources["RootBorder"]) = style.Name switch
        {
            // see-through panes with a bright hairline edge
            "Glass" => (W(0x0C), W(0x22), (Brush)W(0x26), (Brush)W(0x1C), (Brush)W(0x40)),
            // tonal: tiles carry a little accent, hover fills more of it
            "Material" => (A(0x14), A(0x36), transparent, (Brush)A(0x3A), transparent),
            // flat; the dashed outline and a solid 1px frame do the work
            "Mono" => (transparent, W(0x18), transparent, (Brush)transparent, (Brush)W(0x9A)),
            _ => (transparent, W(dark ? (byte)0x14 : (byte)0x0F), transparent, (Brush)A(dark ? (byte)0x26 : (byte)0x1F), transparent),
        };

        // The glass: Windows' own grey for System/Light/Dark, the palette's colour otherwise;
        // the style decides how much of the desktop shows through.
        var tint = theme.Tint ?? (dark ? Color.FromRgb(0x20, 0x20, 0x20) : Color.FromRgb(0xEE, 0xEE, 0xEE));
        byte baseAlpha = theme.Tint != null ? theme.TintAlpha : dark ? (byte)0xC0 : (byte)0xC8;
        byte alpha = (byte)Math.Clamp(baseAlpha * style.TintScale, 0x40, 0xF6);
        Brush fallback = B(0xFF, tint.R, tint.G, tint.B);
        if (acrylic && style.Name == "Glass")
        {
            // a soft sheen across the top, as light catching the glass
            var sheen = new LinearGradientBrush(Color.FromArgb(0x22, 255, 255, 255), Color.FromArgb(0, 255, 255, 255), 90) { EndPoint = new Point(0, 0.45) };
            sheen.Freeze();
            fallback = sheen;
        }
        else if (acrylic) fallback = transparent;
        Resources["FallbackBg"] = fallback;
        Resources["DotRing"] = B(0xFF, tint.R, tint.G, tint.B); // separates the status dot from the icon

        if (_hwnd == IntPtr.Zero) return;
        int darkFlag = dark ? 1 : 0;
        DwmSetWindowAttribute(_hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ref darkFlag, 4);
        int none = DWMSBT_NONE;
        DwmSetWindowAttribute(_hwnd, DWMWA_SYSTEMBACKDROP_TYPE, ref none, 4);
        int corner = style.WindowCorner;
        DwmSetWindowAttribute(_hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ref corner, 4);
        // AABBGGRR tint over the blur.
        SetAcrylic(_hwnd, acrylic, (uint)(alpha << 24 | tint.B << 16 | tint.G << 8 | tint.R));
        UpdateKeepOpenGlyph();
    }

    // ---------------------------------------------------------------- open / close
    /// <summary>Opens above the taskbar of the monitor whose hot corner was hit.</summary>
    internal void OpenAtCorner(RECT corner)
    {
        if (_open && !_closing && _cornerAnchor is { } cur && cur.Left == corner.Left && cur.Top == corner.Top) return;
        if (_open) CloseFlyout(instant: true); // open on another monitor: move it
        _cornerAnchor = corner;
        Open(false, keepAnchor: true);
    }

    public void Open(bool sticky) => Open(sticky, keepAnchor: false);

    private void Open(bool sticky, bool keepAnchor)
    {
        if (!keepAnchor && _cornerAnchor != null)
        {
            // tray icon used while the flyout sits on another monitor: bring it back here
            if (_open) CloseFlyout(instant: true);
            _cornerAnchor = null;
        }
        if (_open && _closing)
        {
            // re-hovered during the close fade: bring it back instead of ignoring the hover
            _closing = false;
            _poll.Start();
            AnimateIn();
        }
        if (_open)
        {
            if (sticky && !_sticky) { _sticky = true; Activate(); Search.Focus(); }
            return;
        }
        var fg = GetForegroundWindow();
        _prevForeground = fg == _hwnd ? _prevForeground : fg;
        _open = true;
        _closing = false;
        _sticky = sticky;
        _outsideSince = null;
        if (Search.Text.Length > 0) Search.Text = "";

        // Start from the hidden state; the close fade otherwise leaves its last value held.
        Root.BeginAnimation(OpacityProperty, null);
        RootShift.BeginAnimation(TranslateTransform.YProperty, null);
        Root.Opacity = 0;

        // Cloaked windows are composed but not drawn, so the user never sees the frame left
        // over from the last close or the window settling to its final size.
        _openWatch.Restart();
        PlaceNearIcon();
        SetCloak(true);
        Show();
        PlaceNearIcon();
        _ = RevealAsync(sticky, ++_openGeneration);
    }

    private readonly Stopwatch _openWatch = new();
    /// <summary>Open request to visible (uncloaked), in ms, for --bench.</summary>
    internal List<double> OpenTimings { get; } = new();

    private void SetCloak(bool on)
    {
        if (_hwnd == IntPtr.Zero) return;
        int v = on ? 1 : 0;
        DwmSetWindowAttribute(_hwnd, DWMWA_CLOAK, ref v, 4);
    }

    private async Task RevealAsync(bool sticky, int generation)
    {
        // Let layout run and WPF present two frames while still cloaked.
        for (int i = 0; i < 2; i++)
        {
            var frame = new TaskCompletionSource();
            void OnRendering(object? s, EventArgs e) { CompositionTarget.Rendering -= OnRendering; frame.TrySetResult(); }
            CompositionTarget.Rendering += OnRendering;
            await frame.Task;
        }
        if (generation != _openGeneration || !_open || _closing) return;
        SetCloak(false);
        OpenTimings.Add(_openWatch.Elapsed.TotalMilliseconds);
        AnimateIn();
        _poll.Start();
        _ = RefreshHomeAssistantAsync();
        if (sticky)
        {
            Activate();
            Search.Focus();
        }
    }

    /// <summary>Opens and stays open until Esc or the keep-open button (used by --open).</summary>
    public void OpenPinned()
    {
        Open(false);
        KeepOpen();
    }

    public void KeepOpen()
    {
        _keepOpen = true;
        UpdateKeepOpenGlyph();
    }

    public void Toggle()
    {
        if (_open && _sticky) CloseFlyout();
        else Open(true);
    }

    public void CloseFlyout(bool instant = false)
    {
        if (!_open) return;
        // An instant close must also cut short a fade already in progress; returning early here
        // let a corner hit during the fade revive the flyout on the monitor it was leaving.
        if (_closing && !instant) return;
        _closing = true;
        _poll.Stop();
        _keepOpen = false;
        UpdateKeepOpenGlyph();
        if (instant)
        {
            Root.BeginAnimation(OpacityProperty, null);
            RootShift.BeginAnimation(TranslateTransform.YProperty, null);
            Finish();
            return;
        }
        var fade = new DoubleAnimation(0, TimeSpan.FromMilliseconds(90));
        fade.Completed += (_, _) => { if (_closing) Finish(); };
        Root.BeginAnimation(OpacityProperty, fade);
        RootShift.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(6, TimeSpan.FromMilliseconds(90)));

        void Finish()
        {
            Hide();
            _open = false;
            _closing = false;
            _sticky = false;
            if (Search.Text.Length > 0) Search.Text = "";
        }
    }

    private void AnimateIn()
    {
        var decel = (IEasingFunction)Resources["Decel"];
        string style = CurrentStyle.Name;
        bool fromTop = _anchorTop != int.MinValue;
        Root.RenderTransformOrigin = new Point(0.5, fromTop ? 0 : 1); // grow out of the taskbar or corner side
        RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, null);
        RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, null);
        RootShift.BeginAnimation(TranslateTransform.YProperty, null);
        TimeSpan Ms(double ms) => TimeSpan.FromMilliseconds(ms);

        // FillBehavior.Stop hands control back to the base value (1) when done, so later
        // triggers such as the dimmed drag state still apply.
        Root.Opacity = 1;
        switch (style)
        {
            case "Glass":
                // springs up from slightly small, overshooting a touch
                var spring = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.45 };
                Root.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, Ms(120)) { FillBehavior = FillBehavior.Stop });
                RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.9, 1, Ms(420)) { EasingFunction = spring });
                RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.9, 1, Ms(420)) { EasingFunction = spring });
                break;
            case "Material":
                // unfolds vertically with a bounce at the end
                var bounce = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.7 };
                Root.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, Ms(90)) { FillBehavior = FillBehavior.Stop });
                RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.55, 1, Ms(380)) { EasingFunction = bounce });
                break;
            case "Mono":
                // hard steps, no easing: a terminal-style reveal
                var steps = new DoubleAnimationUsingKeyFrames { Duration = Ms(200), FillBehavior = FillBehavior.Stop };
                foreach (var (v, t) in new[] { (0.0, 0), (0.34, 50), (0.67, 100), (1.0, 150) })
                    steps.KeyFrames.Add(new DiscreteDoubleKeyFrame(v, KeyTime.FromTimeSpan(Ms(t))));
                Root.BeginAnimation(OpacityProperty, steps);
                break;
            default:
                Root.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, Ms(140)) { FillBehavior = FillBehavior.Stop });
                RootShift.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(fromTop ? -10 : 10, 0, Ms(300)) { EasingFunction = decel });
                break;
        }

        // Tiles cascade in. Key frames hold each tile at 0 from the very first frame; a
        // BeginTime delay would show it at full opacity until its turn came, then blink out.
        int i = 0;
        foreach (var tile in FindTiles(GroupList))
        {
            var delay = Ms(Math.Min(i, 24) * (style == "Mono" ? 14 : 8));
            var fade = Ms(style == "Mono" ? 1 : 180);
            var a = new DoubleAnimationUsingKeyFrames { Duration = delay + fade, FillBehavior = FillBehavior.Stop };
            a.KeyFrames.Add(new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.Zero)));
            a.KeyFrames.Add(new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(delay)));
            a.KeyFrames.Add(style == "Mono"
                ? new DiscreteDoubleKeyFrame(1, KeyTime.FromTimeSpan(delay + fade))
                : new EasingDoubleKeyFrame(1, KeyTime.FromTimeSpan(delay + fade), decel));
            tile.BeginAnimation(OpacityProperty, a);
            i++;
        }
    }

    private static IEnumerable<Border> FindTiles(DependencyObject root)
    {
        int n = VisualTreeHelper.GetChildrenCount(root);
        for (int i = 0; i < n; i++)
        {
            var c = VisualTreeHelper.GetChild(root, i);
            if (c is Border { Name: "Tile" } b && b.IsVisible) yield return b;
            foreach (var d in FindTiles(c)) yield return d;
        }
    }

    private uint MonitorDpi(POINT p)
    {
        var mon = MonitorFromPoint(p, 2);
        return GetDpiForMonitor(mon, 0, out uint dx, out _) == 0 ? dx : 96;
    }

    /// <summary>Positions the window (in physical pixels) above the tray icon, or below it for a top taskbar.</summary>
    private void PlaceNearIcon()
    {
        if (_hwnd == IntPtr.Zero) _hwnd = new WindowInteropHelper(this).EnsureHandle();
        RECT icon;
        if (Anchor is { } r) icon = r;
        else
        {
            GetCursorPos(out var c);
            icon = new RECT { Left = c.X - 8, Right = c.X + 8, Top = c.Y - 8, Bottom = c.Y + 8 };
        }
        var center = new POINT { X = (icon.Left + icon.Right) / 2, Y = (icon.Top + icon.Bottom) / 2 };
        var info = new MONITORINFO { cbSize = System.Runtime.InteropServices.Marshal.SizeOf<MONITORINFO>() };
        GetMonitorInfo(MonitorFromPoint(center, 2), ref info);
        var work = info.rcWork;
        double scale = MonitorDpi(center) / 96.0;

        int w, h;
        if (IsVisible && GetWindowRect(_hwnd, out var wr)) { w = wr.Width; h = wr.Height; }
        else
        {
            Root.Measure(new Size(Width, double.PositiveInfinity));
            w = (int)Math.Ceiling(Width * scale);
            h = (int)Math.Ceiling(Root.DesiredSize.Height * scale);
        }
        int gap = (int)(12 * scale);
        int x = Math.Clamp(center.X - w / 2, work.Left + gap, Math.Max(work.Left + gap, work.Right - w - gap));
        // Hang down from the top when the anchor is in the upper half of its monitor: a top
        // taskbar's tray icon, or a top-corner hot spot.
        bool fromTop = center.Y < (info.rcMonitor.Top + info.rcMonitor.Bottom) / 2;
        int y;
        if (fromTop)
        {
            y = work.Top + gap;
            _anchorTop = y;
            _anchorBottom = int.MinValue;
        }
        else
        {
            y = Math.Max(work.Top + gap, work.Bottom - h - gap);
            _anchorBottom = work.Bottom - gap;
            _anchorTop = int.MinValue;
        }
        SetWindowPos(_hwnd, IntPtr.Zero, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }

    /// <summary>
    /// Keeps the edge nearest the taskbar fixed when content height changes (search, collapse, drop).
    /// Rewriting the pending resize here makes it one atomic move+resize; resizing first and
    /// moving afterwards showed the window jump for a frame.
    /// </summary>
    private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == WM_WINDOWPOSCHANGING && _anchorBottom != int.MinValue)
        {
            var pos = System.Runtime.InteropServices.Marshal.PtrToStructure<WINDOWPOS>(lParam);
            if ((pos.flags & SWP_NOSIZE) == 0 && pos.cy > 0)
            {
                if ((pos.flags & SWP_NOMOVE) != 0 && GetWindowRect(hwnd, out var r))
                {
                    pos.x = r.Left;
                    pos.flags &= ~SWP_NOMOVE;
                }
                pos.y = _anchorBottom - pos.cy;
                System.Runtime.InteropServices.Marshal.StructureToPtr(pos, lParam, false);
            }
        }
        return IntPtr.Zero;
    }

    private void Poll_Tick(object? sender, EventArgs e)
    {
        // Hovering away closes it even after a click inside; only the keep-open pin, a drag,
        // an open menu or a group rename in progress hold it open.
        if (!_open || _keepOpen || _dragging || _menus > 0 || IsRenaming) { _outsideSince = null; return; }
        GetCursorPos(out var p);
        bool inside = GetWindowRect(_hwnd, out var wr) && wr.Inflate(10).Contains(p);
        if (!inside && _cornerAnchor is { } corner)
        {
            // From the corner the natural path to the flyout is diagonal, so allow the whole
            // box spanning the corner and the flyout.
            var box = new RECT
            {
                Left = Math.Min(corner.Left, wr.Left), Top = Math.Min(corner.Top, wr.Top),
                Right = Math.Max(corner.Right, wr.Right), Bottom = Math.Max(corner.Bottom, wr.Bottom),
            };
            inside = box.Contains(p);
        }
        else if (!inside && _iconRect() is { } ir)
        {
            // icon, plus the strip between it and the flyout
            var corridor = new RECT
            {
                Left = Math.Min(ir.Left, wr.Left), Right = Math.Max(ir.Right, wr.Right),
                Top = Math.Min(ir.Top, wr.Bottom), Bottom = Math.Max(ir.Bottom, wr.Top),
            };
            inside = ir.Inflate(4).Contains(p) || (corridor.Contains(p) && p.X >= ir.Left - 40 && p.X <= ir.Right + 40);
        }
        if (inside) { _outsideSince = null; return; }
        _outsideSince ??= DateTime.UtcNow;
        if ((DateTime.UtcNow - _outsideSince.Value).TotalMilliseconds >= _cfg.Settings.CloseDelayMs) CloseFlyout();
    }

    private void KeepOpen_Click(object sender, RoutedEventArgs e)
    {
        _keepOpen = !_keepOpen;
        UpdateKeepOpenGlyph();
    }

    private void UpdateKeepOpenGlyph()
    {
        KeepOpenButton.Content = _keepOpen ? "" : "";
        KeepOpenButton.Foreground = _keepOpen ? (Brush)Resources["AccentText"] : (Brush)Resources["TextSecondary"];
    }

    // ---------------------------------------------------------------- launching
    private async void Launch(LauncherItem item, bool admin = false)
    {
        var prev = _prevForeground;
        CloseFlyout(instant: true);
        if (item.Kind == ItemKind.HomeAssistant && string.IsNullOrEmpty(item.Arguments) && item.HaState == "on"
            && MessageBox.Show($"Turn off {item.Name}?", "TrayLauncher", MessageBoxButton.OKCancel, MessageBoxImage.Question,
                MessageBoxResult.Cancel, MessageBoxOptions.DefaultDesktopOnly) != MessageBoxResult.OK)
            return;
        try { await ActionRunner.RunAsync(item, prev, admin); }
        catch (Exception ex) { MessageBox.Show($"Couldn't run \"{item.Name}\".\n\n{ex.Message}", "TrayLauncher"); return; }
        if (item.Kind == ItemKind.HomeAssistant) await FollowHomeAssistantAsync(item);
    }

    // ---------------------------------------------------------------- Home Assistant tiles
    private IEnumerable<LauncherItem> HomeAssistantItems => _cfg.Groups.SelectMany(g => g.Items).Where(i => i.Kind == ItemKind.HomeAssistant);

    /// <summary>Reads every Home Assistant tile's state; a failure shows as "unavailable" (amber dot).</summary>
    internal async Task RefreshHomeAssistantAsync()
    {
        foreach (var item in HomeAssistantItems.ToList())
        {
            try { item.HaState = (await HomeAssistant.GetStateAsync(item.Target)).state; }
            catch (Exception ex)
            {
                item.HaState = "unavailable";
                File.AppendAllText(Path.Combine(LauncherConfig.Folder, "error.log"), $"{DateTime.Now:s} Home Assistant {item.Target}: {ex.Message}\n");
            }
        }
    }

    /// <summary>
    /// After a press, keeps reading for up to 2 minutes until the state flips: a wake-on-LAN
    /// switch only reads "on" once the PC boots and answers ping.
    /// </summary>
    private async Task FollowHomeAssistantAsync(LauncherItem item)
    {
        string? before = item.HaState;
        for (int i = 0; i < 24; i++)
        {
            await Task.Delay(5000);
            try { item.HaState = (await HomeAssistant.GetStateAsync(item.Target)).state; } catch { }
            if (item.HaState != before) return;
        }
    }

    private void Tile_MouseDown(object sender, MouseButtonEventArgs e)
    {
        _pressItem = (sender as FrameworkElement)?.Tag as LauncherItem;
        _pressPoint = e.GetPosition(this);
    }

    private void Tile_MouseUp(object sender, MouseButtonEventArgs e)
    {
        var item = (sender as FrameworkElement)?.Tag as LauncherItem;
        if (item != null && item == _pressItem && !_dragging) Launch(item, Keyboard.Modifiers == (ModifierKeys.Control | ModifierKeys.Shift));
        _pressItem = null;
    }

    // ---------------------------------------------------------------- drag and drop
    private void Tile_MouseMove(object sender, MouseEventArgs e)
    {
        if (_pressItem == null || e.LeftButton != MouseButtonState.Pressed || _dragging || Search.Text.Length > 0) return;
        var d = e.GetPosition(this) - _pressPoint;
        if (Math.Abs(d.X) < SystemParameters.MinimumHorizontalDragDistance && Math.Abs(d.Y) < SystemParameters.MinimumVerticalDragDistance) return;

        var item = _pressItem;
        _pressItem = null;
        _dragOrigin = GroupOf(item);
        if (_dragOrigin == null) return;
        _dragOriginIndex = _dragOrigin.Items.IndexOf(item);
        _dragging = true;
        _dropped = false;
        _lastLiveMove = null;
        item.IsDragging = true;
        // Hold the window size still while dragging; sections gaining or losing a row would
        // otherwise resize and re-anchor the window on every crossing.
        SizeToContent = SizeToContent.Manual;
        Height = ActualHeight;
        try
        {
            DragDrop.DoDragDrop((DependencyObject)sender, new DataObject(DragFormat, item.Id), DragDropEffects.Move);
        }
        finally
        {
            item.IsDragging = false;
            _dragging = false;
            ClearValue(HeightProperty);
            SizeToContent = SizeToContent.Height;
            var now = GroupOf(item);
            if (!_dropped && now != null)
            {
                // cancelled (Esc or dropped outside): put it back
                now.Items.Remove(item);
                _dragOrigin.Items.Insert(Math.Min(_dragOriginIndex, _dragOrigin.Items.Count), item);
            }
            else if (now != null)
            {
                if (now.IsPinned && !_dragOrigin.IsPinned) item.HomeGroup = _dragOrigin.Id;
                else if (!now.IsPinned) item.HomeGroup = null;
            }
            _cfg.Save();
        }
    }

    private LauncherGroup? GroupOf(LauncherItem item) => _cfg.Groups.FirstOrDefault(g => g.Items.Contains(item));
    private LauncherItem? ItemById(string id) => _cfg.Groups.SelectMany(g => g.Items).FirstOrDefault(i => i.Id == id);

    private static T? FindChild<T>(DependencyObject root) where T : DependencyObject
    {
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
        {
            var c = VisualTreeHelper.GetChild(root, i);
            if (c is T t) return t;
            if (FindChild<T>(c) is { } found) return found;
        }
        return null;
    }

    private void MoveLive(LauncherItem item, LauncherGroup target, int index)
    {
        // A move reflows the sections, which slides different content under a cursor that
        // hasn't moved. Acting on that would bounce the tile back and forth, so after each
        // move wait until the pointer itself travels a few pixels.
        GetCursorPos(out var p);
        if (_lastLiveMove is { } last && Math.Abs(p.X - last.X) + Math.Abs(p.Y - last.Y) < 6) return;

        var from = GroupOf(item);
        if (from == null) return;
        if (from == target)
        {
            int cur = from.Items.IndexOf(item);
            index = Math.Clamp(index, 0, from.Items.Count - 1);
            if (cur == index) return;
            from.Items.Move(cur, index);
        }
        else
        {
            from.Items.Remove(item);
            target.Items.Insert(Math.Clamp(index, 0, target.Items.Count), item);
        }
        _lastLiveMove = p;
    }

    private void Tiles_DragEnter(object sender, DragEventArgs e) => Tiles_DragOver(sender, e);

    private void Tiles_DragOver(object sender, DragEventArgs e)
    {
        var ic = (ItemsControl)sender;
        var group = (LauncherGroup)ic.Tag;
        if (e.Data.GetDataPresent(DragFormat))
        {
            var item = ItemById((string)e.Data.GetData(DragFormat));
            var panel = FindChild<AnimatedWrapPanel>(ic);
            if (item != null && panel != null) MoveLive(item, group, panel.IndexAt(e.GetPosition(panel)));
            e.Effects = DragDropEffects.Move;
        }
        else e.Effects = e.Data.GetDataPresent(DataFormats.FileDrop) || e.Data.GetDataPresent(DataFormats.UnicodeText)
            ? DragDropEffects.Copy | DragDropEffects.Link : DragDropEffects.None;
        e.Handled = true;
    }

    private void Tiles_Drop(object sender, DragEventArgs e)
    {
        var ic = (ItemsControl)sender;
        var group = (LauncherGroup)ic.Tag;
        int index = FindChild<AnimatedWrapPanel>(ic) is { } panel ? panel.IndexAt(e.GetPosition(panel)) : group.Items.Count;
        HandleDrop(e, group, index);
    }

    private void Header_DragOver(object sender, DragEventArgs e)
    {
        var group = (LauncherGroup)((FrameworkElement)sender).Tag;
        if (e.Data.GetDataPresent(DragFormat))
        {
            if (ItemById((string)e.Data.GetData(DragFormat)) is { } item && GroupOf(item) != group)
                MoveLive(item, group, group.Items.Count);
            if (group.Collapsed) group.Collapsed = false;
            e.Effects = DragDropEffects.Move;
        }
        else e.Effects = e.Data.GetDataPresent(DataFormats.FileDrop) ? DragDropEffects.Copy : DragDropEffects.None;
        e.Handled = true;
    }

    private void Header_Drop(object sender, DragEventArgs e)
    {
        var group = (LauncherGroup)((FrameworkElement)sender).Tag;
        HandleDrop(e, group, group.Items.Count);
    }

    private void HandleDrop(DragEventArgs e, LauncherGroup group, int index)
    {
        e.Handled = true;
        if (e.Data.GetDataPresent(DragFormat))
        {
            _dropped = true;
            return;
        }
        var added = new List<LauncherItem>();
        if (e.Data.GetData(DataFormats.FileDrop) is string[] files)
            added.AddRange(files.Select(ItemFromPath));
        else if (e.Data.GetData(DataFormats.UnicodeText) is string text && Uri.TryCreate(text.Trim(), UriKind.Absolute, out var uri))
            added.Add(new LauncherItem { Kind = ItemKind.Url, Target = uri.ToString(), Name = uri.Host });
        index = Math.Clamp(index, 0, group.Items.Count);
        foreach (var it in added) group.Items.Insert(index++, it);
        if (added.Count > 0) _cfg.Save();
    }

    public static LauncherItem ItemFromPath(string path)
    {
        if (path.EndsWith(".url", StringComparison.OrdinalIgnoreCase))
        {
            var line = File.ReadLines(path).FirstOrDefault(l => l.StartsWith("URL=", StringComparison.OrdinalIgnoreCase));
            if (line != null)
                return new LauncherItem { Kind = ItemKind.Url, Target = line[4..], Name = Path.GetFileNameWithoutExtension(path), Icon = path };
        }
        string name = Directory.Exists(path) ? new DirectoryInfo(path).Name : Path.GetFileNameWithoutExtension(path);
        if (path.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            var desc = FileVersionInfo.GetVersionInfo(path).FileDescription;
            if (!string.IsNullOrWhiteSpace(desc) && desc.Length <= 28) name = desc.Trim();
        }
        return new LauncherItem { Kind = ItemKind.App, Target = path, Name = name };
    }

    private void AutoScroll(object sender, DragEventArgs e)
    {
        var p = e.GetPosition(Scroller);
        if (p.Y < 24 && p.Y > -40) Scroller.ScrollToVerticalOffset(Scroller.VerticalOffset - 8);
        else if (p.Y > Scroller.ActualHeight - 24 && p.Y < Scroller.ActualHeight + 40) Scroller.ScrollToVerticalOffset(Scroller.VerticalOffset + 8);
    }

    // ---------------------------------------------------------------- search
    private void Search_TextChanged(object sender, TextChangedEventArgs e)
    {
        string q = Search.Text.Trim();
        foreach (var g in _cfg.Groups)
        {
            var view = CollectionViewSource.GetDefaultView(g.Items);
            view.Filter = q.Length == 0 ? null : o => o is LauncherItem i &&
                (i.Name.Contains(q, StringComparison.OrdinalIgnoreCase) || i.Target.Contains(q, StringComparison.OrdinalIgnoreCase));
            g.Hidden = q.Length > 0 && view.IsEmpty;
        }
    }

    private void Search_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Enter) return;
        var first = _cfg.Groups.Where(g => !g.Hidden && !g.Collapsed)
            .SelectMany(g => CollectionViewSource.GetDefaultView(g.Items).Cast<LauncherItem>()).FirstOrDefault();
        if (first != null) Launch(first);
        e.Handled = true;
    }

    // ---------------------------------------------------------------- menus
    private ContextMenu Track(ContextMenu m)
    {
        // A context menu inherits its font from the element it opens on. The header buttons
        // use the icon font, which has no letters, so the "..." menu drew every word as boxes.
        m.FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI");
        m.FontSize = 14;
        m.Opened += (_, _) => _menus++;
        m.Closed += (_, _) => _menus = Math.Max(0, _menus - 1);
        return m;
    }

    private static MenuItem Mi(string header, Action click, string? glyph = null, bool? check = null)
    {
        // "_" marks a keyboard shortcut in a WPF menu and is dropped, so promotion_master showed
        // as "promotionmaster"; doubling it shows it as typed.
        var mi = new MenuItem { Header = header.Replace("_", "__") };
        if (glyph != null) mi.Icon = new TextBlock { Text = glyph, FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"), FontSize = 14 };
        if (check != null) { mi.IsCheckable = true; mi.IsChecked = check.Value; }
        mi.Click += (_, _) => click();
        return mi;
    }

    /// <summary>Opens a tile's right-click menu by item name (the --tilemenu test switch).</summary>
    public void OpenTileMenu(string name)
    {
        var tile = FindTiles(GroupList).FirstOrDefault(t => t.Tag is LauncherItem i && i.Name.Equals(name, StringComparison.OrdinalIgnoreCase));
        if (tile == null || !BuildTileMenu(tile)) return;
        var menu = tile.ContextMenu!;
        menu.PlacementTarget = tile;
        // a real right-click opens at the pointer; here the pointer could be anywhere
        menu.Placement = System.Windows.Controls.Primitives.PlacementMode.Bottom;
        menu.Closed += (_, _) => menu.Placement = System.Windows.Controls.Primitives.PlacementMode.MousePoint;
        menu.IsOpen = true;
    }

    private void Tile_ContextMenuOpening(object sender, ContextMenuEventArgs e)
    {
        if (!BuildTileMenu((FrameworkElement)sender)) e.Handled = true;
    }

    /// <summary>Fills a tile's context menu; false when the tile's item is gone.</summary>
    private bool BuildTileMenu(FrameworkElement fe)
    {
        var item = (LauncherItem)fe.Tag;
        var group = GroupOf(item);
        if (group == null) return false;
        _pressItem = null;

        var m = fe.ContextMenu ?? new ContextMenu();
        m.Items.Clear();
        m.Items.Add(Mi("Open", () => Launch(item), ""));
        AddJumpList(m, item);
        if (item.Kind == ItemKind.App)
        {
            m.Items.Add(Mi("Run as administrator", () => Launch(item, admin: true), ""));
            string path = IconLoader.ResolvePath(item.Target);
            if (File.Exists(path) || Directory.Exists(path))
                m.Items.Add(Mi("Open file location", () =>
                {
                    CloseFlyout(true);
                    Process.Start("explorer.exe", $"/select,\"{path}\"");
                }, ""));
        }
        if (item.Kind == ItemKind.App) m.Items.Add(PlacementMenu(item));
        m.Items.Add(new Separator());
        if (group.IsPinned) m.Items.Add(Mi("Unpin", () => Unpin(item), ""));
        else m.Items.Add(Mi("Pin to top", () => Pin(item, group), ""));

        var move = new MenuItem { Header = "Move to", Icon = new TextBlock { Text = "", FontFamily = new FontFamily("Segoe Fluent Icons"), FontSize = 14 } };
        foreach (var g in _cfg.Groups.Where(g => g != group && !g.IsPinned))
            move.Items.Add(Mi(g.Name, () => { group.Items.Remove(item); g.Items.Add(item); item.HomeGroup = null; _cfg.Save(); }));
        move.Items.Add(new Separator());
        move.Items.Add(Mi("New group…", () =>
        {
            var g = new LauncherGroup { Name = "New group" };
            _cfg.Groups.Add(g);
            group.Items.Remove(item);
            g.Items.Add(item);
            _cfg.Save();
            Dispatcher.BeginInvoke(() => BeginRename(g), DispatcherPriority.Loaded);
        }));
        m.Items.Add(move);
        m.Items.Add(Mi("Edit…", () => EditItem(item, group), ""));
        m.Items.Add(Mi("Remove", () => { group.Items.Remove(item); _cfg.Save(); }, ""));
        if (fe.ContextMenu == null) fe.ContextMenu = m;
        if (m.Tag == null) { Track(m); m.Tag = "tracked"; }
        return true;
    }

    /// <summary>
    /// The app's own jump list (what right-clicking it in Start shows), right under Open:
    /// its tasks, then each named category under a small heading.
    /// </summary>
    private void AddJumpList(ContextMenu m, LauncherItem item)
    {
        var cats = JumpLists.For(item);
        if (cats.Count == 0) return;
        foreach (var cat in cats)
        {
            if (cat.Entries.Count == 0) continue;
            m.Items.Add(new Separator());
            if (cat.Name != null)
                m.Items.Add(new MenuItem { Header = cat.Name.Replace("_", "__"), IsEnabled = false, FontWeight = FontWeights.SemiBold });
            foreach (var entry in cat.Entries)
            {
                var mi = Mi(entry.Title, () =>
                {
                    CloseFlyout(instant: true);
                    try { JumpLists.Run(entry); }
                    catch (Exception ex) { MessageBox.Show($"Couldn't open \"{entry.Title}\".\n\n{ex.Message}", "TrayLauncher"); }
                });
                if (item.Image is { } img) mi.Icon = new Image { Source = img, Width = 16, Height = 16 };
                m.Items.Add(mi);
            }
        }
    }

    /// <summary>"Window position" submenu: save from one of the item's open windows, or clear.</summary>
    private MenuItem PlacementMenu(LauncherItem item)
    {
        var menu = new MenuItem
        {
            Header = "Window position",
            Icon = new TextBlock { Text = "", FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"), FontSize = 14 },
        };
        if (item.Placement is { } saved)
            menu.Items.Add(new MenuItem { Header = $"Opens at {saved}", IsEnabled = false });

        var windows = WindowPlacer.CandidatesFor(item);
        if (windows.Count == 0)
            menu.Items.Add(new MenuItem { Header = "Open it, move it where you want, then save here", IsEnabled = false });
        foreach (var w in windows)
        {
            string title = w.Title.Length > 40 ? w.Title[..40] + "…" : w.Title;
            menu.Items.Add(Mi($"Save from \"{title}\"  ({w.Rect.Width}×{w.Rect.Height} at {w.Rect.Left},{w.Rect.Top})", () =>
            {
                item.Placement = WindowPlacer.Capture(w);
                _cfg.Save();
            }, ""));
        }
        if (item.Placement != null)
        {
            menu.Items.Add(new Separator());
            menu.Items.Add(Mi("Clear saved position", () => { item.Placement = null; _cfg.Save(); }, ""));
        }
        return menu;
    }

    private void Pin(LauncherItem item, LauncherGroup from)
    {
        from.Items.Remove(item);
        item.HomeGroup = from.Id;
        _cfg.Pinned.Items.Add(item);
        _cfg.Save();
    }

    private void Unpin(LauncherItem item)
    {
        var home = _cfg.Groups.FirstOrDefault(g => g.Id == item.HomeGroup && !g.IsPinned)
                   ?? _cfg.Groups.FirstOrDefault(g => !g.IsPinned);
        if (home == null) { home = new LauncherGroup { Name = "Apps" }; _cfg.Groups.Add(home); }
        _cfg.Pinned.Items.Remove(item);
        item.HomeGroup = null;
        home.Items.Insert(0, item);
        _cfg.Save();
    }

    private void GroupHeader_Click(object sender, MouseButtonEventArgs e)
    {
        var g = (LauncherGroup)((FrameworkElement)sender).Tag;
        if (g.IsPinned || e.OriginalSource is TextBox) return;
        g.Collapsed = !g.Collapsed;
        _cfg.Save();
    }

    private void GroupHeader_ContextMenuOpening(object sender, ContextMenuEventArgs e)
    {
        var fe = (FrameworkElement)sender;
        var g = (LauncherGroup)fe.Tag;
        var m = fe.ContextMenu ?? new ContextMenu();
        m.Items.Clear();
        int idx = _cfg.Groups.IndexOf(g);
        if (!g.IsPinned)
        {
            m.Items.Add(Mi("Rename", () => BeginRename(g), ""));
            m.Items.Add(Mi(g.Collapsed ? "Expand" : "Collapse", () => { g.Collapsed = !g.Collapsed; _cfg.Save(); }, g.Collapsed ? "" : ""));
            if (idx > 1) m.Items.Add(Mi("Move up", () => { _cfg.Groups.Move(idx, idx - 1); _cfg.Save(); }, ""));
            if (idx < _cfg.Groups.Count - 1) m.Items.Add(Mi("Move down", () => { _cfg.Groups.Move(idx, idx + 1); _cfg.Save(); }, ""));
            m.Items.Add(new Separator());
        }
        m.Items.Add(Mi("Add item here…", () => EditItem(null, g.IsPinned ? null : g), ""));
        m.Items.Add(Mi("New group", NewGroup, ""));
        if (!g.IsPinned)
        {
            m.Items.Add(new Separator());
            m.Items.Add(Mi("Delete group", () => DeleteGroup(g), ""));
        }
        if (fe.ContextMenu == null) fe.ContextMenu = m;
        if (m.Tag == null) { Track(m); m.Tag = "tracked"; }
    }

    private void DeleteGroup(LauncherGroup g)
    {
        if (g.Items.Count > 0)
        {
            _menus++;
            var r = MessageBox.Show($"Delete \"{g.Name}\" and its {g.Items.Count} item(s)?", "TrayLauncher", MessageBoxButton.OKCancel, MessageBoxImage.Warning);
            _menus--;
            if (r != MessageBoxResult.OK) return;
        }
        _cfg.Groups.Remove(g);
        _cfg.Save();
    }

    private void NewGroup()
    {
        var g = new LauncherGroup { Name = "New group" };
        _cfg.Groups.Add(g);
        _cfg.Save();
        Dispatcher.BeginInvoke(() => BeginRename(g), DispatcherPriority.Loaded);
    }

    private bool IsRenaming => Keyboard.FocusedElement is TextBox { Name: "RenameBox" };

    private void BeginRename(LauncherGroup g)
    {
        if (GroupList.ItemContainerGenerator.ContainerFromItem(g) is not ContentPresenter cp) return;
        cp.ApplyTemplate();
        if (cp.ContentTemplate.FindName("RenameBox", cp) is not TextBox box) return;
        if (cp.ContentTemplate.FindName("GroupName", cp) is TextBlock label) label.Visibility = Visibility.Hidden;
        box.Text = g.Name;
        box.Visibility = Visibility.Visible;
        _sticky = true;
        Activate();
        box.Focus();
        box.SelectAll();
        box.BringIntoView();
    }

    private void EndRename(TextBox box, bool commit)
    {
        if (box.Visibility != Visibility.Visible) return;
        var g = (LauncherGroup)box.Tag;
        if (commit && !string.IsNullOrWhiteSpace(box.Text)) { g.Name = box.Text.Trim(); _cfg.Save(); }
        box.Visibility = Visibility.Collapsed;
        if (box.Parent is Grid grid && grid.Children[0] is TextBlock label) label.Visibility = Visibility.Visible;
    }

    private void RenameBox_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key is Key.Enter or Key.Escape)
        {
            EndRename((TextBox)sender, e.Key == Key.Enter);
            e.Handled = true;
        }
    }

    private void RenameBox_LostFocus(object sender, KeyboardFocusChangedEventArgs e) => EndRename((TextBox)sender, true);

    private void Add_Click(object sender, RoutedEventArgs e) => EditItem(null, null);

    private void More_Click(object sender, RoutedEventArgs e) => OpenMoreMenu();

    /// <summary>Opens the "..." menu under its button (also used by the --menu test switch).</summary>
    public void OpenMoreMenu()
    {
        var m = BuildMainMenu();
        m.PlacementTarget = MoreButton;
        m.Placement = System.Windows.Controls.Primitives.PlacementMode.Bottom;
        m.IsOpen = true;
    }

    public ContextMenu BuildMainMenu()
    {
        var m = Track(new ContextMenu());
        if (AvailableUpdate is { } update)
        {
            m.Items.Add(Mi($"Update to version {update.Version.ToString(3)}", () => _ = InstallUpdateAsync(update), ""));
            m.Items.Add(new Separator());
        }
        m.Items.Add(Mi("Add item…", () => EditItem(null, null), ""));
        m.Items.Add(Mi("New group", () => { Open(true); NewGroup(); }, ""));
        m.Items.Add(Mi("Import from Stream Deck…", ImportStreamDeck, ""));
        m.Items.Add(new Separator());

        var cols = new MenuItem { Header = "Columns" };
        for (int c = 4; c <= 8; c++)
        {
            int n = c;
            cols.Items.Add(Mi(n.ToString(), () => { _cfg.Settings.Columns = n; _cfg.Save(); ApplySettings(); }, check: _cfg.Settings.Columns == n));
        }
        m.Items.Add(cols);
        m.Items.Add(Mi("Show labels", () => { _cfg.Settings.ShowLabels = !_cfg.Settings.ShowLabels; _cfg.Save(); ApplySettings(); }, check: _cfg.Settings.ShowLabels));
        var styleMenu = new MenuItem { Header = "Style" };
        foreach (var s in LookStyle.All)
            styleMenu.Items.Add(Mi(s.Name, () => { _cfg.Settings.Style = s.Name; _cfg.Save(); ApplyTheme(); }, check: _cfg.Settings.Style == s.Name));
        m.Items.Add(styleMenu);
        var theme = new MenuItem { Header = "Theme" };
        foreach (var t in Theme.All)
        {
            if (t.Name == "Midnight") theme.Items.Add(new Separator()); // palettes after the Windows-following three
            var item = Mi(t.Name, () => { _cfg.Settings.Theme = t.Name; _cfg.Save(); ApplyTheme(); }, check: _cfg.Settings.Theme == t.Name);
            if (t.Accent is { } swatch)
                item.Icon = new Border { Width = 12, Height = 12, CornerRadius = new CornerRadius(6), Background = new SolidColorBrush(swatch) };
            theme.Items.Add(item);
        }
        m.Items.Add(theme);
        m.Items.Add(Mi("Acrylic background", () => { _cfg.Settings.Acrylic = !_cfg.Settings.Acrylic; _cfg.Save(); ApplyTheme(); }, check: _cfg.Settings.Acrylic));
        m.Items.Add(HotCornerMenu());
        m.Items.Add(Mi("Open when hovering the tray icon", () =>
        {
            _cfg.Settings.OpenOnTrayHover = !_cfg.Settings.OpenOnTrayHover;
            _cfg.Save();
            TrayHoverChanged?.Invoke(_cfg.Settings.OpenOnTrayHover);
        }, check: _cfg.Settings.OpenOnTrayHover));
        m.Items.Add(new Separator());
        bool startup = _cfg.Settings.StartWithWindows ?? Startup.Enabled;
        m.Items.Add(Mi("Start with Windows", () =>
        {
            _cfg.Settings.StartWithWindows = !startup;
            Startup.Enabled = !startup;
            _cfg.Save();
        }, check: startup));
        m.Items.Add(Mi("Open settings folder", () =>
        {
            Directory.CreateDirectory(LauncherConfig.Folder);
            CloseFlyout(true);
            Process.Start("explorer.exe", $"\"{LauncherConfig.Folder}\"");
        }, ""));
        m.Items.Add(Mi("Exit", () => Application.Current.Shutdown(), ""));
        // above Exit, which is the last item
        m.Items.Insert(m.Items.Count - 1, Mi($"About TrayLauncher {Updater.CurrentText}…", () =>
        {
            CloseFlyout(true);
            Process.Start(new ProcessStartInfo("https://mversion.com/apps/traylauncher/") { UseShellExecute = true });
        }, ""));
        return m;
    }

    /// <summary>Set when GitHub has a newer release; the ... menu then offers it at the top.</summary>
    internal Updater.Update? AvailableUpdate { get; set; }

    /// <summary>Raised when "Open when hovering the tray icon" is switched.</summary>
    public event Action<bool>? TrayHoverChanged;

    private async Task InstallUpdateAsync(Updater.Update update)
    {
        CloseFlyout(true);
        if (!Updater.IsInstalled)
        {
            // a copy run from a build folder is replaced by building, not by the installer
            Process.Start(new ProcessStartInfo(update.Page) { UseShellExecute = true });
            return;
        }
        try
        {
            await Updater.InstallAsync(update);
            Application.Current.Shutdown(); // the installer replaces the files, then starts the new version
        }
        catch (Exception ex)
        {
            MessageBox.Show($"The update didn't install.\n\n{ex.Message}", "TrayLauncher");
        }
    }

    /// <summary>"Hot corners" > one submenu per monitor > its four corners as toggles.</summary>
    private MenuItem HotCornerMenu()
    {
        var root = new MenuItem { Header = "Hot corners" };
        var spots = _cfg.Settings.HotSpots ??= new();
        // left to right, as the monitors are arranged
        foreach (var mon in HotCorners.Monitors().OrderBy(x => x.Bounds.Left))
        {
            int count = spots.Count(s => s.Monitor == mon.Id);
            var sub = new MenuItem { Header = count > 0 ? $"{mon.Label}  ·  {count} on" : mon.Label };
            foreach (var corner in HotCorners.Corners)
            {
                string label = corner switch { "TopLeft" => "Top left", "TopRight" => "Top right", "BottomLeft" => "Bottom left", _ => "Bottom right" };
                bool on = spots.Any(s => s.Monitor == mon.Id && s.Corner == corner);
                sub.Items.Add(Mi(label, () =>
                {
                    if (on) spots.RemoveAll(s => s.Monitor == mon.Id && s.Corner == corner);
                    else spots.Add(new HotSpot { Monitor = mon.Id, Corner = corner });
                    _cfg.Save();
                }, check: on));
            }
            root.Items.Add(sub);
        }
        return root;
    }

    // ---------------------------------------------------------------- dialogs
    private void EditItem(LauncherItem? item, LauncherGroup? group)
    {
        CloseFlyout(true);
        var target = group ?? (item != null ? GroupOf(item) : null) ?? _cfg.Groups.FirstOrDefault(g => !g.IsPinned) ?? _cfg.Pinned;
        var dlg = new ItemEditorWindow(_cfg, item, target);
        if (dlg.ShowDialog() == true) _cfg.Save();
        Open(true);
    }

    public void ImportStreamDeck()
    {
        CloseFlyout(true);
        var dlg = new ImportWindow(_cfg);
        if (dlg.ShowDialog() == true) _cfg.Save();
        Open(true);
    }
}

internal static class Startup
{
    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string Name = "TrayLauncher";

    /// <summary>True when the Run entry starts this exe, not an older copy somewhere else.</summary>
    public static bool PointsHere
    {
        get
        {
            using var k = Registry.CurrentUser.OpenSubKey(RunKey);
            return string.Equals((k?.GetValue(Name) as string)?.Trim('"'), Environment.ProcessPath, StringComparison.OrdinalIgnoreCase);
        }
    }

    public static bool Enabled
    {
        get
        {
            using var k = Registry.CurrentUser.OpenSubKey(RunKey);
            return k?.GetValue(Name) != null;
        }
        set
        {
            using var k = Registry.CurrentUser.CreateSubKey(RunKey);
            if (value) k.SetValue(Name, $"\"{Environment.ProcessPath}\"");
            else k.DeleteValue(Name, false);
        }
    }
}
