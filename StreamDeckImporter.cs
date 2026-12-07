using System.IO;
using System.Text.Json;

namespace TrayLauncher;

public sealed class ImportCandidate : Observable
{
    private bool _selected;
    public string Group { get; init; } = "";
    public string Title { get; init; } = "";
    public string Uuid { get; init; } = "";
    public string? ImagePath { get; init; }
    public LauncherItem? Item { get; init; }
    public string? Reason { get; init; }
    public bool AlreadyImported { get; init; }
    public bool CanImport => Item != null;
    public bool Selected { get => _selected; set => Set(ref _selected, value && CanImport); }
    public string Detail => Item == null ? Reason ?? "" : AlreadyImported ? $"{Item.Kind} · already imported" : $"{Item.Kind}: {Short(Item.Target)}";
    private static string Short(string s) { s = s.Replace("\n", " "); return s.Length > 70 ? s[..70] + "…" : s; }
}

/// <summary>Reads Stream Deck 6/7 profiles (ProfilesV3, falling back to V2) and maps buttons to launcher items.</summary>
internal static class StreamDeckImporter
{
    private static string SdRoot => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Elgato", "StreamDeck");

    private static readonly HashSet<string> NavigationActions = new(StringComparer.OrdinalIgnoreCase)
    {
        "com.elgato.streamdeck.profile.backtoparent", "com.elgato.streamdeck.profile.openchild",
        "com.elgato.streamdeck.profile.rotate", "com.elgato.streamdeck.page.next", "com.elgato.streamdeck.page.previous",
        "com.elgato.streamdeck.page", "com.elgato.volume-controller.back-to-profile",
    };

    public static List<ImportCandidate> Scan(ISet<string> existingSourceIds)
    {
        var results = new List<ImportCandidate>();
        string root = Path.Combine(SdRoot, "ProfilesV3");
        if (!Directory.Exists(root)) root = Path.Combine(SdRoot, "ProfilesV2");
        if (!Directory.Exists(root)) return results;

        var pluginIcons = LoadPluginIcons();

        foreach (var profileDir in Directory.GetDirectories(root, "*.sdProfile"))
        {
            string profileName = Path.GetFileNameWithoutExtension(profileDir);
            var pageOrder = new List<string>();
            try
            {
                using var pm = JsonDocument.Parse(File.ReadAllText(Path.Combine(profileDir, "manifest.json")));
                if (pm.RootElement.TryGetProperty("Name", out var n)) profileName = n.GetString() ?? profileName;
                if (pm.RootElement.TryGetProperty("PreconfiguredName", out _)) continue; // plugin-installed stock profiles
                if (pm.RootElement.TryGetProperty("Pages", out var pages) && pages.TryGetProperty("Pages", out var list))
                    pageOrder = list.EnumerateArray().Select(p => p.GetString() ?? "").ToList();
            }
            catch { continue; }

            string pagesDir = Path.Combine(profileDir, "Profiles");
            if (!Directory.Exists(pagesDir)) continue;

            // Folder buttons point at a child page by id; use their titles to name those pages.
            var folderNames = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            var pageDocs = new List<(string id, string dir, JsonDocument doc)>();
            foreach (var pageDir in Directory.GetDirectories(pagesDir))
            {
                string mf = Path.Combine(pageDir, "manifest.json");
                if (!File.Exists(mf)) continue;
                try { pageDocs.Add((Path.GetFileName(pageDir), pageDir, JsonDocument.Parse(File.ReadAllText(mf)))); }
                catch { }
            }
            foreach (var (_, _, doc) in pageDocs)
                foreach (var a in Actions(doc))
                    if (Str(a, "UUID") == "com.elgato.streamdeck.profile.openchild"
                        && a.TryGetProperty("Settings", out var s) && s.ValueKind == JsonValueKind.Object
                        && Str(s, "ProfileUUID") is { } child)
                        folderNames[child] = TitleOf(a) ?? "Folder";

            foreach (var (id, dir, doc) in pageDocs)
            {
                int idx = pageOrder.FindIndex(p => p.Equals(id, StringComparison.OrdinalIgnoreCase));
                string group = folderNames.TryGetValue(id, out var fname) ? $"{profileName} · {fname}"
                    : pageOrder.Count > 1 && idx > 0 ? $"{profileName} · page {idx + 1}"
                    : profileName;

                foreach (var a in Actions(doc))
                {
                    string uuid = Str(a, "UUID") ?? "";
                    if (NavigationActions.Contains(uuid)) continue;
                    string actionId = Str(a, "ActionID") ?? Guid.NewGuid().ToString();
                    string title = TitleOf(a) ?? Str(a, "Name") ?? uuid;

                    string? image = null;
                    if (a.TryGetProperty("States", out var states) && states.ValueKind == JsonValueKind.Array && states.GetArrayLength() > 0
                        && Str(states[0], "Image") is { } rel)
                        image = Path.Combine(dir, rel.Replace('/', Path.DirectorySeparatorChar));
                    if (image == null || !File.Exists(image)) image = pluginIcons.GetValueOrDefault(uuid);

                    var (item, reason) = Map(uuid, a.TryGetProperty("Settings", out var st) ? st : default, title);
                    if (item != null)
                    {
                        item.SourceId = actionId;
                        item.Name = title;
                    }
                    results.Add(new ImportCandidate
                    {
                        Group = group, Title = title, Uuid = uuid, ImagePath = image, Item = item, Reason = reason,
                        AlreadyImported = existingSourceIds.Contains(actionId),
                        Selected = item != null && !existingSourceIds.Contains(actionId),
                    });
                }
            }
            foreach (var p in pageDocs) p.doc.Dispose();
        }
        return results;
    }

    private static IEnumerable<JsonElement> Actions(JsonDocument doc)
    {
        if (!doc.RootElement.TryGetProperty("Controllers", out var ctrls)) yield break;
        foreach (var c in ctrls.EnumerateArray())
            if (c.TryGetProperty("Actions", out var acts) && acts.ValueKind == JsonValueKind.Object)
                foreach (var p in acts.EnumerateObject()) yield return p.Value;
    }

    private static string? Str(JsonElement e, string prop) =>
        e.ValueKind == JsonValueKind.Object && e.TryGetProperty(prop, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() : null;

    private static string? TitleOf(JsonElement a)
    {
        if (a.TryGetProperty("States", out var states) && states.ValueKind == JsonValueKind.Array && states.GetArrayLength() > 0)
        {
            string? t = Str(states[0], "Title");
            if (!string.IsNullOrWhiteSpace(t)) return t.Replace("\n", " ").Trim();
        }
        return null;
    }

    private static (LauncherItem? item, string? reason) Map(string uuid, JsonElement s, string title)
    {
        bool has = s.ValueKind == JsonValueKind.Object;
        switch (uuid)
        {
            case "com.elgato.streamdeck.system.open":
                {
                    string raw = has ? Str(s, "path") ?? "" : "";
                    var (path, args) = SplitCommand(raw);
                    return path == "" ? (null, "No path set") : (new LauncherItem { Kind = ItemKind.App, Target = path, Arguments = args }, null);
                }
            case "com.elgato.streamdeck.system.website":
                {
                    string url = has ? Str(s, "path") ?? "" : "";
                    return url == "" ? (null, "No URL set") : (new LauncherItem { Kind = ItemKind.Url, Target = url }, null);
                }
            case "com.elgato.streamdeck.system.text":
                return (new LauncherItem
                {
                    Kind = ItemKind.Text,
                    Target = has ? Str(s, "pastedText") ?? "" : "",
                    AppendEnter = has && s.TryGetProperty("isSendingEnter", out var e) && e.ValueKind == JsonValueKind.True,
                }, null);
            case "com.elgato.streamdeck.system.hotkey":
            case "com.elgato.streamdeck.system.hotkeyswitch":
                {
                    var chords = has ? Hotkeys(s) : new();
                    if (chords.Count == 0) return (null, "No hotkey set");
                    return (new LauncherItem
                    {
                        Kind = uuid.EndsWith("switch") ? ItemKind.HotkeySwitch : ItemKind.Hotkey,
                        Target = string.Join("; ", chords),
                    }, null);
                }
            case "com.elgato.streamdeck.system.multimedia":
                {
                    int idx = has && s.TryGetProperty("actionIdx", out var i) && i.TryGetInt32(out int v) ? v : 0;
                    string[] map = { "PlayPause", "Next", "Previous", "Stop", "VolumeUp", "VolumeDown", "Mute" };
                    return (new LauncherItem { Kind = ItemKind.Media, Target = map[Math.Clamp(idx, 0, map.Length - 1)] }, null);
                }
            case "com.barraider.advancedlauncher":
                {
                    string app = has ? Str(s, "application") ?? "" : "";
                    if (app == "") return (null, "No application set");
                    return (new LauncherItem
                    {
                        Kind = ItemKind.App,
                        Target = app.Replace('/', '\\'),
                        Arguments = has ? Str(s, "appArguments") : null,
                        WorkingDir = has ? Str(s, "appStartIn") : null,
                        RunAsAdmin = has && s.TryGetProperty("runAsAdmin", out var ra) && ra.ValueKind == JsonValueKind.True,
                    }, null);
                }
            case "com.barraider.supermacro":
                return (new LauncherItem { Kind = ItemKind.Macro, Target = has ? Str(s, "inputText") ?? "" : "", KeyDelayMs = Delay(s) }, null);
            case "com.barraider.supermacrotoggle":
                return (new LauncherItem
                {
                    Kind = ItemKind.MacroToggle,
                    Target = has ? Str(s, "inputText") ?? "" : "",
                    Alternate = has ? Str(s, "secondaryText") : null,
                    KeyDelayMs = Delay(s),
                }, null);
            case "com.elgato.volume-controller.auto-detection.volume-up":
                return (new LauncherItem { Kind = ItemKind.Media, Target = "VolumeUp" }, null);
            case "com.elgato.volume-controller.auto-detection.volume-down":
                return (new LauncherItem { Kind = ItemKind.Media, Target = "VolumeDown" }, null);
            case "com.elgato.volume-controller.auto-detection.mute":
                return (new LauncherItem { Kind = ItemKind.Media, Target = "Mute" }, null);
            case "com.lostdomain.zoom.mutetoggle":
                return (new LauncherItem { Kind = ItemKind.Zoom, Target = "Mute" }, null);
            case "com.lostdomain.zoom.videotoggle":
                return (new LauncherItem { Kind = ItemKind.Zoom, Target = "Video" }, null);
            case "com.lostdomain.zoom.sharetoggle":
                return (new LauncherItem { Kind = ItemKind.Zoom, Target = "Share" }, null);
            case "com.lostdomain.zoom.leave":
                return (new LauncherItem { Kind = ItemKind.Zoom, Target = "Leave" }, null);
            case "com.lostdomain.zoom.focus":
                return (new LauncherItem { Kind = ItemKind.Zoom, Target = "Focus" }, null);
        }
        if (uuid.StartsWith("com.elgato.volume-controller")) return (null, "Per-app volume needs Stream Deck");
        return (null, "Plugin action, needs Stream Deck to run");
    }

    private static int Delay(JsonElement s) =>
        s.ValueKind == JsonValueKind.Object && s.TryGetProperty("delay", out var d) && d.TryGetInt32(out int v) ? v : 10;

    private static List<string> Hotkeys(JsonElement s)
    {
        var list = new List<string>();
        if (!s.TryGetProperty("Hotkeys", out var hk) || hk.ValueKind != JsonValueKind.Array) return list;
        foreach (var h in hk.EnumerateArray())
        {
            int vk = h.TryGetProperty("VKeyCode", out var v) && v.TryGetInt32(out int k) ? k : -1;
            if (vk <= 0) continue;
            bool B(string p) => h.TryGetProperty(p, out var x) && x.ValueKind == JsonValueKind.True;
            list.Add(ActionRunner.FormatChord(vk, B("KeyCtrl"), B("KeyShift"), B("KeyOption"), B("KeyCmd")));
        }
        return list;
    }

    /// <summary>Splits "\"C:\\x y\\app.exe\" --flag" into path and arguments.</summary>
    public static (string path, string? args) SplitCommand(string raw)
    {
        raw = raw.Trim();
        if (raw.StartsWith('"'))
        {
            int end = raw.IndexOf('"', 1);
            if (end > 0) return (raw[1..end], raw[(end + 1)..].Trim() is { Length: > 0 } a ? a : null);
        }
        return (raw, null);
    }

    /// <summary>Default key images declared by installed plugins, keyed by action UUID.</summary>
    private static Dictionary<string, string> LoadPluginIcons()
    {
        var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        string plugins = Path.Combine(SdRoot, "Plugins");
        if (!Directory.Exists(plugins)) return map;
        foreach (var dir in Directory.GetDirectories(plugins))
        {
            try
            {
                using var doc = JsonDocument.Parse(File.ReadAllText(Path.Combine(dir, "manifest.json")));
                if (!doc.RootElement.TryGetProperty("Actions", out var acts)) continue;
                foreach (var a in acts.EnumerateArray())
                {
                    string? uuid = Str(a, "UUID");
                    string? img = a.TryGetProperty("States", out var st) && st.ValueKind == JsonValueKind.Array && st.GetArrayLength() > 0
                        ? Str(st[0], "Image") : null;
                    img ??= Str(a, "Icon");
                    if (uuid == null || img == null) continue;
                    foreach (var cand in new[] { img + "@2x.png", img + ".png", img })
                    {
                        string p = Path.Combine(dir, cand.Replace('/', Path.DirectorySeparatorChar));
                        if (File.Exists(p)) { map[uuid] = p; break; }
                    }
                }
            }
            catch { }
        }
        return map;
    }

    /// <summary>Copies the button image into our own folder so the item survives profile edits.</summary>
    public static string? CopyIcon(string? source, string id)
    {
        if (source == null || !File.Exists(source)) return null;
        Directory.CreateDirectory(LauncherConfig.IconFolder);
        string dest = Path.Combine(LauncherConfig.IconFolder, id + Path.GetExtension(source));
        File.Copy(source, dest, true);
        return dest;
    }
}
