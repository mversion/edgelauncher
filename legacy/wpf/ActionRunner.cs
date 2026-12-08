using System.Diagnostics;
using System.Text.RegularExpressions;
using System.Windows.Input;
using static TrayLauncher.Native;

namespace TrayLauncher;

/// <summary>Executes launcher items. Keyboard actions go to the window that had focus before the flyout.</summary>
internal static partial class ActionRunner
{
    public static bool NeedsTargetWindow(LauncherItem item) =>
        item.Kind is ItemKind.Hotkey or ItemKind.HotkeySwitch or ItemKind.Text or ItemKind.Macro or ItemKind.MacroToggle;

    public static async Task RunAsync(LauncherItem item, IntPtr previousForeground, bool forceAdmin = false)
    {
        switch (item.Kind)
        {
            case ItemKind.App:
                var before = item.Placement != null ? WindowPlacer.Snapshot() : null;
                Launch(item, forceAdmin);
                if (before != null) await WindowPlacer.PlaceNewWindowAsync(item, before);
                break;
            case ItemKind.Url:
                string url = item.Target.Contains("://") ? item.Target : "https://" + item.Target;
                Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
                break;
            case ItemKind.Media:
                Media(item.Target);
                break;
            case ItemKind.Zoom:
                await ZoomAsync(item.Target);
                break;
            case ItemKind.HomeAssistant:
                // the flyout has already asked before anything that turns a device off
                await HomeAssistant.CallAsync(item.Target, item.Arguments is { Length: > 0 } svc ? svc
                    : item.HaState == "on" ? "turn_off" : "turn_on");
                break;
            default:
                await RestoreFocusAsync(previousForeground);
                switch (item.Kind)
                {
                    case ItemKind.Hotkey:
                        foreach (var chord in item.Target.Split(';', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
                        {
                            Chord(chord);
                            await Task.Delay(40);
                        }
                        break;
                    case ItemKind.HotkeySwitch:
                        var parts = item.Target.Split(';', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
                        if (parts.Length > 0) Chord(parts[item.ToggleState && parts.Length > 1 ? 1 : 0]);
                        item.ToggleState = !item.ToggleState;
                        break;
                    case ItemKind.Text:
                        await TypeTextAsync(item.Target, item.KeyDelayMs);
                        if (item.AppendEnter) Tap(0x0D);
                        break;
                    case ItemKind.Macro:
                        await SuperMacroAsync(item.Target, item.KeyDelayMs);
                        break;
                    case ItemKind.MacroToggle:
                        string macro = item.ToggleState && !string.IsNullOrEmpty(item.Alternate) ? item.Alternate : item.Target;
                        item.ToggleState = !item.ToggleState;
                        await SuperMacroAsync(macro, item.KeyDelayMs);
                        break;
                }
                break;
        }
    }

    private static void Launch(LauncherItem item, bool forceAdmin)
    {
        string target = Environment.ExpandEnvironmentVariables(item.Target.Trim().Trim('"'));
        var psi = new ProcessStartInfo(target)
        {
            UseShellExecute = true,
            Arguments = Environment.ExpandEnvironmentVariables(item.Arguments ?? ""),
        };
        if (!string.IsNullOrWhiteSpace(item.WorkingDir)) psi.WorkingDirectory = Environment.ExpandEnvironmentVariables(item.WorkingDir);
        else if (System.IO.Path.IsPathRooted(target)) psi.WorkingDirectory = System.IO.Path.GetDirectoryName(target) ?? "";
        if (forceAdmin || item.RunAsAdmin) psi.Verb = "runas";
        try { Process.Start(psi); }
        catch (System.ComponentModel.Win32Exception ex) when (ex.NativeErrorCode == 1223) { } // UAC prompt cancelled
    }

    public static async Task RestoreFocusAsync(IntPtr hwnd)
    {
        if (hwnd == IntPtr.Zero || !IsWindow(hwnd)) return;
        SetForegroundWindow(hwnd);
        await Task.Delay(80);
    }

    // --- media -------------------------------------------------------------------
    private static void Media(string what)
    {
        ushort vk = what switch
        {
            "Next" => 0xB0,
            "Previous" => 0xB1,
            "Stop" => 0xB2,
            "VolumeMute" or "Mute" => 0xAD,
            "VolumeDown" => 0xAE,
            "VolumeUp" => 0xAF,
            _ => 0xB3, // play/pause
        };
        Tap(vk, extended: true);
    }

    // --- Zoom: uses Zoom's own default shortcuts on its meeting window -------------
    private static async Task ZoomAsync(string what)
    {
        IntPtr win = FindZoomMeetingWindow();
        if (win == IntPtr.Zero) return;
        if (IsIconic(win)) ShowWindow(win, 9);
        SetForegroundWindow(win);
        await Task.Delay(120);
        switch (what)
        {
            case "Mute": Chord("Alt+A"); break;
            case "Video": Chord("Alt+V"); break;
            case "Share": Chord("Alt+S"); break;
            case "Leave": Chord("Alt+Q"); break;
        }
    }

    private static unsafe IntPtr FindZoomMeetingWindow()
    {
        var zoomPids = Process.GetProcessesByName("Zoom").Select(p => (uint)p.Id).ToHashSet();
        if (zoomPids.Count == 0) return IntPtr.Zero;
        IntPtr best = IntPtr.Zero, any = IntPtr.Zero;
        EnumWindows((h, _) =>
        {
            GetWindowThreadProcessId(h, out uint pid);
            if (!zoomPids.Contains(pid) || !IsWindowVisible(h)) return true;
            char* buf = stackalloc char[256];
            int n = GetWindowText(h, buf, 256);
            string title = new(buf, 0, n);
            if (title.Contains("Meeting", StringComparison.OrdinalIgnoreCase)) { best = h; return false; }
            if (n > 0 && any == IntPtr.Zero) any = h;
            return true;
        }, IntPtr.Zero);
        return best != IntPtr.Zero ? best : any;
    }

    // --- keyboard primitives ---------------------------------------------------------
    private static readonly HashSet<ushort> ExtendedKeys = new()
    {
        0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x5B, 0x5C, 0x5D, 0x6F, 0x90, 0xA3, 0xA5,
    };

    private static Native.INPUT Key(ushort vk, bool up, bool extended = false) => new()
    {
        type = INPUT_KEYBOARD,
        u = new INPUTUNION
        {
            ki = new KEYBDINPUT
            {
                wVk = vk,
                dwFlags = (up ? KEYEVENTF_KEYUP : 0) | (extended || ExtendedKeys.Contains(vk) ? KEYEVENTF_EXTENDEDKEY : 0),
            },
        },
    };

    private static void Send(params Native.INPUT[] inputs) =>
        SendInput((uint)inputs.Length, inputs, System.Runtime.InteropServices.Marshal.SizeOf<Native.INPUT>());

    private static void Tap(ushort vk, bool extended = false) => Send(Key(vk, false, extended), Key(vk, true, extended));

    private static void Combo(IReadOnlyList<ushort> keys)
    {
        var list = new List<Native.INPUT>();
        foreach (var k in keys) list.Add(Key(k, false));
        for (int i = keys.Count - 1; i >= 0; i--) list.Add(Key(keys[i], true));
        Send(list.ToArray());
    }

    /// <summary>Presses a chord such as "Ctrl+Shift+Esc" or "Win+Ctrl+Right".</summary>
    public static void Chord(string chord)
    {
        var keys = chord.Split('+', StringSplitOptions.TrimEntries).Select(KeyFromName).Where(k => k != 0).ToList();
        if (keys.Count > 0) Combo(keys);
    }

    /// <summary>Types text as one SendInput batch (Task.Delay's ~15 ms floor makes per-key delays far too slow).</summary>
    private static Task TypeTextAsync(string text, int delay)
    {
        var list = new List<Native.INPUT>();
        foreach (char c in text.Replace("\r\n", "\n"))
        {
            if (c == '\n')
            {
                list.Add(Key(0x0D, false));
                list.Add(Key(0x0D, true));
                continue;
            }
            list.Add(new Native.INPUT { type = INPUT_KEYBOARD, u = new INPUTUNION { ki = new KEYBDINPUT { wScan = c, dwFlags = KEYEVENTF_UNICODE } } });
            list.Add(new Native.INPUT { type = INPUT_KEYBOARD, u = new INPUTUNION { ki = new KEYBDINPUT { wScan = c, dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } } });
        }
        if (list.Count > 0) Send(list.ToArray());
        return Task.Delay(Math.Max(delay, 1));
    }

    // --- BarRaider Super Macro: {{Key}}, {{Mod}{Key}}, {{pause:ms}}, plain text, newline = Enter ---
    [GeneratedRegex(@"\{\{(.*?)\}\}")]
    private static partial Regex MacroToken();

    private static async Task SuperMacroAsync(string macro, int delay)
    {
        int pos = 0;
        foreach (Match m in MacroToken().Matches(macro))
        {
            if (m.Index > pos) await TypeTextAsync(macro[pos..m.Index], delay);
            pos = m.Index + m.Length;

            string body = m.Groups[1].Value; // e.g. "Ctrl}{c" or "pause:400" or "Enter"
            if (body.StartsWith("pause:", StringComparison.OrdinalIgnoreCase))
            {
                if (int.TryParse(body[6..], out int ms)) await Task.Delay(ms);
                continue;
            }
            var keys = body.Split("}{").Select(KeyFromName).Where(k => k != 0).ToList();
            if (keys.Count > 0) Combo(keys);
            await Task.Delay(delay);
        }
        if (pos < macro.Length) await TypeTextAsync(macro[pos..], delay);
    }

    public static ushort KeyFromName(string name)
    {
        string n = name.Trim();
        if (n.Length == 1)
        {
            char c = n[0];
            if (char.IsLetterOrDigit(c)) return char.ToUpperInvariant(c);
            short scan = VkKeyScan(c);
            return scan == -1 ? (ushort)0 : (ushort)(scan & 0xFF);
        }
        switch (n.ToLowerInvariant())
        {
            case "ctrl" or "control" or "lctrl": return 0x11;
            case "rctrl": return 0xA3;
            case "shift" or "lshift": return 0x10;
            case "rshift": return 0xA1;
            case "alt" or "lalt" or "option": return 0x12;
            case "ralt": return 0xA5;
            case "win" or "lwin" or "cmd" or "meta": return 0x5B;
            case "enter" or "return": return 0x0D;
            case "tab": return 0x09;
            case "esc" or "escape": return 0x1B;
            case "space": return 0x20;
            case "backspace" or "back": return 0x08;
            case "delete" or "del": return 0x2E;
            case "insert" or "ins": return 0x2D;
            case "home": return 0x24;
            case "end": return 0x23;
            case "pageup" or "pgup": return 0x21;
            case "pagedown" or "pgdn": return 0x22;
            case "left" or "arrowleft": return 0x25;
            case "up" or "arrowup": return 0x26;
            case "right" or "arrowright": return 0x27;
            case "down" or "arrowdown": return 0x28;
            case "add" or "plus": return 0x6B;
            case "subtract" or "minus": return 0x6D;
            case "multiply": return 0x6A;
            case "divide": return 0x6F;
            case "printscreen" or "prtsc": return 0x2C;
            case "capslock": return 0x14;
            case "apps" or "menu": return 0x5D;
        }
        if ((n[0] == 'F' || n[0] == 'f') && int.TryParse(n[1..], out int f) && f is >= 1 and <= 24) return (ushort)(0x6F + f);
        if (Enum.TryParse<Key>(n, true, out var wpfKey)) return (ushort)KeyInterop.VirtualKeyFromKey(wpfKey);
        return 0;
    }

    /// <summary>Formats a Stream Deck hotkey record ("VKeyCode" + modifier flags) as "Ctrl+Alt+X".</summary>
    public static string FormatChord(int vk, bool ctrl, bool shift, bool alt, bool win)
    {
        var parts = new List<string>();
        if (win) parts.Add("Win");
        if (ctrl) parts.Add("Ctrl");
        if (alt) parts.Add("Alt");
        if (shift) parts.Add("Shift");
        parts.Add(vk switch
        {
            >= 0x30 and <= 0x39 or >= 0x41 and <= 0x5A => ((char)vk).ToString(),
            >= 0x70 and <= 0x87 => "F" + (vk - 0x6F),
            0x25 => "Left", 0x26 => "Up", 0x27 => "Right", 0x28 => "Down",
            0x09 => "Tab", 0x0D => "Enter", 0x1B => "Esc", 0x20 => "Space", 0x08 => "Backspace", 0x2E => "Delete",
            0x24 => "Home", 0x23 => "End", 0x21 => "PageUp", 0x22 => "PageDown", 0x2D => "Insert",
            _ => KeyInterop.KeyFromVirtualKey(vk).ToString(),
        });
        return string.Join("+", parts);
    }
}
