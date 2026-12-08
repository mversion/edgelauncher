using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Windows.Media;

namespace TrayLauncher;

public enum ItemKind
{
    App,          // exe, shortcut, document or folder (shell-executed)
    Url,
    Hotkey,       // one or more chords, "Ctrl+Shift+Esc; Alt+Tab"
    HotkeySwitch, // alternates between the first and second chord
    Text,         // typed into the window that had focus
    Macro,        // BarRaider Super Macro syntax
    MacroToggle,  // Super Macro Toggle: Target, then Alternate, then Target...
    Media,        // PlayPause, Next, Previous, Stop, VolumeUp, VolumeDown, Mute
    Zoom,         // Mute, Video, Share, Leave, Focus
    HomeAssistant, // Target = entity id; on when off, off (after asking) when on
}

public abstract class Observable : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;
    protected void Set<T>(ref T field, T value, [CallerMemberName] string? name = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value)) return;
        field = value;
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
    }
    protected void Raise(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

public sealed class LauncherItem : Observable
{
    private string _name = "";
    private string _target = "";
    private string? _icon;
    private ImageSource? _image;

    public string Id { get; set; } = Guid.NewGuid().ToString("N");
    public string Name { get => _name; set => Set(ref _name, value); }
    public ItemKind Kind { get; set; }
    public string Target { get => _target; set { Set(ref _target, value); InvalidateImage(); } }
    public string? Arguments { get; set; }
    public string? WorkingDir { get; set; }
    public string? Alternate { get; set; }
    public bool RunAsAdmin { get; set; }
    public bool AppendEnter { get; set; }
    public int KeyDelayMs { get; set; } = 10;
    /// <summary>Custom icon file (png/ico/exe). Falls back to the target's shell icon, then a glyph.</summary>
    public string? Icon { get => _icon; set { Set(ref _icon, value); InvalidateImage(); } }
    /// <summary>Group the item returns to when unpinned.</summary>
    public string? HomeGroup { get; set; }
    /// <summary>Stream Deck ActionID, used to skip duplicates on re-import.</summary>
    public string? SourceId { get; set; }
    /// <summary>Where to put the window this item opens; applied by the launcher after starting it.</summary>
    public WindowPlacement? Placement { get => _placement; set { _placement = value; Raise(nameof(Tooltip)); } }
    private WindowPlacement? _placement;

    [JsonIgnore] public bool ToggleState { get; set; }

    private bool _isDragging;
    [JsonIgnore] public bool IsDragging { get => _isDragging; set => Set(ref _isDragging, value); }

    private string? _haState;
    /// <summary>Last state read from Home Assistant ("on", "off", "unavailable"); drives the tile's dot.</summary>
    [JsonIgnore] public string? HaState { get => _haState; set { Set(ref _haState, value); Raise(nameof(Tooltip)); } }

    [JsonIgnore]
    public ImageSource? Image => _image ??= IconLoader.Load(this);

    [JsonIgnore]
    public string Glyph => Kind switch
    {
        ItemKind.Url => "",
        ItemKind.Hotkey or ItemKind.HotkeySwitch => "",
        ItemKind.Text => "",
        ItemKind.Macro or ItemKind.MacroToggle => "",
        ItemKind.Media => Target switch
        {
            "VolumeUp" => "",
            "VolumeDown" => "",
            "Mute" => "",
            "Next" => "",
            "Previous" => "",
            "Stop" => "",
            _ => "",
        },
        ItemKind.HomeAssistant => "", // PC
        ItemKind.Zoom => Target switch
        {
            "Mute" => "",
            "Video" => "",
            "Share" => "",
            "Leave" => "",
            _ => "",
        },
        _ => "",
    };

    [JsonIgnore]
    public string Tooltip => Kind switch
    {
        ItemKind.App => (string.IsNullOrEmpty(Arguments) ? $"{Name}\n{Target}" : $"{Name}\n{Target} {Arguments}")
                        + (Placement != null ? $"\nOpens at {Placement}" : ""),
        ItemKind.Url => $"{Name}\n{Target}",
        ItemKind.HomeAssistant => $"{Name}\n{Target}: {HaState ?? "checking…"}\n" +
                                  (HaState == "on" ? "Click to turn off (asks first)" : "Click to turn on"),
        ItemKind.Text or ItemKind.Macro or ItemKind.MacroToggle =>
            $"{Name}\n{(Target.Length > 120 ? Target[..120] + "…" : Target)}",
        _ => $"{Name}\n{Kind}: {Target}",
    };

    public void InvalidateImage()
    {
        _image = null;
        Raise(nameof(Image));
    }

    public LauncherItem Clone() => (LauncherItem)MemberwiseClone();
}

/// <summary>Outer window rect in physical screen pixels, as GetWindowRect reports it.</summary>
public sealed class WindowPlacement
{
    public int X { get; set; }
    public int Y { get; set; }
    public int Width { get; set; }
    public int Height { get; set; }
    /// <summary>Title when saved; also used to recognise the window if its process can't be matched.</summary>
    public string? Title { get; set; }

    public override string ToString() => $"{Width}×{Height} at {X},{Y}";
}

public sealed class LauncherGroup : Observable
{
    public const string PinnedId = "pinned";
    private string _name = "";
    private bool _collapsed;

    public string Id { get; set; } = Guid.NewGuid().ToString("N");
    public string Name { get => _name; set => Set(ref _name, value); }
    public bool Collapsed { get => _collapsed; set => Set(ref _collapsed, value); }
    public ObservableCollection<LauncherItem> Items { get; set; } = new();

    [JsonIgnore] public bool IsPinned => Id == PinnedId;

    private bool _hidden;
    /// <summary>Set while searching when no item in the group matches.</summary>
    [JsonIgnore] public bool Hidden { get => _hidden; set => Set(ref _hidden, value); }
}

public sealed class Settings
{
    public int Columns { get; set; } = 5;
    public bool ShowLabels { get; set; } = true;
    /// <summary>"System", "Light" or "Dark".</summary>
    public string Theme { get; set; } = "System";
    /// <summary>"Fluent", "Glass", "Material" or "Mono": shape and motion, separate from colours.</summary>
    public string Style { get; set; } = "Fluent";
    public bool Acrylic { get; set; } = true;
    /// <summary>
    /// Saved here and re-applied at every start, not only written to the registry once: the
    /// registry write from a copy started inside Claude may have gone to Claude's private copy.
    /// </summary>
    public bool? StartWithWindows { get; set; }
    public int CloseDelayMs { get; set; } = 350;
    /// <summary>
    /// Superseded by <see cref="HotSpots"/>; only read once to migrate older configs. A new
    /// install starts with every monitor's bottom-right corner on, so a single screen works too.
    /// </summary>
    public string HotCorner { get; set; } = "All";
    /// <summary>Open when the pointer rests on the tray icon. Off by default: clicking it opens.</summary>
    public bool OpenOnTrayHover { get; set; }
    /// <summary>
    /// Home Assistant sign-in for Home Assistant tiles: a PowerShell Export-Clixml credential
    /// whose user name is the Home Assistant address and whose password is a long-lived token.
    /// Empty means home-assistant.xml in the data folder.
    /// </summary>
    public string? HomeAssistantCredential { get; set; }
    /// <summary>Corners that open the flyout. Null until migrated from <see cref="HotCorner"/>.</summary>
    public List<HotSpot>? HotSpots { get; set; }
    /// <summary>How long the cursor must rest in the corner before the flyout opens.</summary>
    public int HotCornerDelayMs { get; set; } = 200;
}

public sealed class HotSpot
{
    /// <summary>Monitor model code from its EDID (e.g. PHLC154), stable across reboots and rearranging.</summary>
    public string Monitor { get; set; } = "";
    /// <summary>TopLeft, TopRight, BottomLeft or BottomRight.</summary>
    public string Corner { get; set; } = "BottomRight";
}

public sealed class LauncherConfig
{
    public Settings Settings { get; set; } = new();
    public ObservableCollection<LauncherGroup> Groups { get; set; } = new();

    /// <summary>
    /// %USERPROFILE%\.traylauncher, not AppData: a program started from a Store app (Claude is
    /// one) gets a private copy of AppData, so settings saved there by one copy of the launcher
    /// were invisible to a copy started normally. The user profile root isn't redirected.
    /// </summary>
    public static string Folder => FolderOverride ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".traylauncher");

    /// <summary>Set by --data &lt;folder&gt;, e.g. to run a demo set of tiles for screenshots.</summary>
    public static string? FolderOverride { get; set; }

    /// <summary>Where versions up to 2026-10-30 kept their files.</summary>
    private static string LegacyFolder => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TrayLauncher");
    public static string FilePath => Path.Combine(Folder, "config.json");
    public static string IconFolder => Path.Combine(Folder, "icons");

    private static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        Converters = { new JsonStringEnumConverter() },
    };

    [JsonIgnore] public LauncherGroup Pinned => Groups.First(g => g.IsPinned);

    /// <summary>First run on the new folder: bring config and icons over from the AppData folder.</summary>
    private static void MigrateLegacy()
    {
        string legacyConfig = Path.Combine(LegacyFolder, "config.json");
        if (FolderOverride != null || File.Exists(FilePath) || !File.Exists(legacyConfig)) return;
        Directory.CreateDirectory(Folder);
        foreach (var file in Directory.GetFiles(LegacyFolder))
            File.Copy(file, Path.Combine(Folder, Path.GetFileName(file)), false);
        string legacyIcons = Path.Combine(LegacyFolder, "icons");
        if (Directory.Exists(legacyIcons))
        {
            Directory.CreateDirectory(IconFolder);
            foreach (var file in Directory.GetFiles(legacyIcons))
                File.Copy(file, Path.Combine(IconFolder, Path.GetFileName(file)), true);
        }
    }

    public static LauncherConfig Load()
    {
        MigrateLegacy();
        LauncherConfig cfg;
        try
        {
            cfg = File.Exists(FilePath)
                ? JsonSerializer.Deserialize<LauncherConfig>(File.ReadAllText(FilePath), Json) ?? new()
                : Default();
        }
        catch (Exception ex)
        {
            // Keep the broken file for inspection rather than silently overwriting it.
            File.Copy(FilePath, FilePath + ".broken", true);
            System.Windows.MessageBox.Show($"config.json could not be read and was saved as config.json.broken.\n\n{ex.Message}", "TrayLauncher");
            cfg = Default();
        }
        if (!cfg.Groups.Any(g => g.IsPinned))
            cfg.Groups.Insert(0, new LauncherGroup { Id = LauncherGroup.PinnedId, Name = "Pinned" });
        // Imported icons were saved under the old folder; point them at the copies here.
        foreach (var item in cfg.Groups.SelectMany(g => g.Items))
            if (item.Icon != null && item.Icon.StartsWith(LegacyFolder + "\\", StringComparison.OrdinalIgnoreCase))
                item.Icon = Path.Combine(Folder, item.Icon[(LegacyFolder.Length + 1)..]);
        return cfg;
    }

    private static LauncherConfig Default()
    {
        var cfg = new LauncherConfig();
        cfg.Groups.Add(new LauncherGroup { Id = LauncherGroup.PinnedId, Name = "Pinned" });
        var apps = new LauncherGroup { Name = "Apps" };
        string win = Environment.GetFolderPath(Environment.SpecialFolder.Windows);
        apps.Items.Add(new LauncherItem { Name = "Explorer", Kind = ItemKind.App, Target = Path.Combine(win, "explorer.exe") });
        apps.Items.Add(new LauncherItem { Name = "Terminal", Kind = ItemKind.App, Target = "wt.exe" });
        apps.Items.Add(new LauncherItem { Name = "Task Manager", Kind = ItemKind.App, Target = "taskmgr.exe" });
        apps.Items.Add(new LauncherItem { Name = "Notepad", Kind = ItemKind.App, Target = "notepad.exe" });
        cfg.Groups.Add(apps);
        var media = new LauncherGroup { Name = "Media" };
        foreach (var (n, t) in new[] { ("Play / pause", "PlayPause"), ("Next", "Next"), ("Volume down", "VolumeDown"), ("Volume up", "VolumeUp"), ("Mute", "Mute") })
            media.Items.Add(new LauncherItem { Name = n, Kind = ItemKind.Media, Target = t });
        cfg.Groups.Add(media);
        return cfg;
    }

    public void Save()
    {
        Directory.CreateDirectory(Folder);
        string tmp = FilePath + ".tmp";
        File.WriteAllText(tmp, JsonSerializer.Serialize(this, Json));
        File.Move(tmp, FilePath, true);
    }
}
