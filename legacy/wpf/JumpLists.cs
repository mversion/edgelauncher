using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

namespace TrayLauncher;

/// <summary>
/// Reads the jump lists apps publish for Start and the taskbar (the right-click menu with
/// tasks like "New Chat" and categories like "New Code Session") so a tile can show the same.
/// They live in %APPDATA%\Microsoft\Windows\Recent\CustomDestinations as *.customDestinations-ms:
/// per category a header, then serialized shell links (a CLSID followed by IPersistStream data).
/// </summary>
internal static class JumpLists
{
    public sealed record Entry(string Title, string Path, string Arguments);
    public sealed record Category(string? Name, IReadOnlyList<Entry> Entries);

    private static string Folder => System.IO.Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"Microsoft\Windows\Recent\CustomDestinations");

    private static readonly Dictionary<string, (DateTime stamp, List<Category> cats)> Cache = new(StringComparer.OrdinalIgnoreCase);
    private const uint Footer = 0xBABFFBAB;

    /// <summary>The jump list belonging to a tile's target, or an empty list.</summary>
    public static List<Category> For(LauncherItem item)
    {
        if (item.Kind != ItemKind.App || !Directory.Exists(Folder)) return new();
        var matches = Matcher(item);
        if (matches == null) return new();
        foreach (var file in Directory.GetFiles(Folder, "*.customDestinations-ms"))
        {
            var cats = Read(file);
            if (cats.SelectMany(c => c.Entries).Any(e => matches(e.Path))) return cats;
        }
        return new();
    }

    /// <summary>
    /// Which link paths count as this app. Jump list entries point back at the app's exe; for a
    /// packaged app (shell:AppsFolder\Name_publisher!App) that exe sits in a versioned
    /// WindowsApps folder, so match on the package's name and publisher id instead.
    /// </summary>
    private static Func<string, bool>? Matcher(LauncherItem item)
    {
        string target = item.Target.Trim().Trim('"');
        if (target.StartsWith(@"shell:AppsFolder\", StringComparison.OrdinalIgnoreCase))
        {
            string family = target[@"shell:AppsFolder\".Length..].Split('!')[0]; // Claude_pzs8sxrjxfjjc
            int us = family.LastIndexOf('_');
            if (us <= 0) return null;
            string name = family[..us], publisher = family[(us + 1)..];
            return p => p.Contains(@"\WindowsApps\" + name + "_", StringComparison.OrdinalIgnoreCase)
                        && p.Contains("__" + publisher + @"\", StringComparison.OrdinalIgnoreCase);
        }
        string exe = IconLoader.ResolvePath(target);
        if (exe.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase) && File.Exists(exe)) exe = ResolveShortcut(exe) ?? exe;
        if (!exe.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) return null;
        return p => string.Equals(Environment.ExpandEnvironmentVariables(p), exe, StringComparison.OrdinalIgnoreCase);
    }

    private static List<Category> Read(string file)
    {
        var stamp = File.GetLastWriteTimeUtc(file);
        if (Cache.TryGetValue(file, out var hit) && hit.stamp == stamp) return hit.cats;
        var cats = new List<Category>();
        try { cats = Parse(File.ReadAllBytes(file)); }
        catch { /* unreadable or a newer format: treat as no jump list */ }
        Cache[file] = (stamp, cats);
        return cats;
    }

    private static List<Category> Parse(byte[] data)
    {
        var cats = new List<Category>();
        int pos = 12; // version, category count, reserved
        int count = BitConverter.ToInt32(data, 4);
        for (int c = 0; c < count && pos + 4 <= data.Length; c++)
        {
            int type = BitConverter.ToInt32(data, pos); pos += 4;
            string? name = null;
            if (type == 0)
            {
                int len = BitConverter.ToUInt16(data, pos); pos += 2;
                name = Encoding.Unicode.GetString(data, pos, len * 2); pos += len * 2;
            }
            else if (type == 1)
            {
                pos += 4; // a known category (Frequent/Recent): Windows fills it, no entries here
                if (BitConverter.ToUInt32(data, pos) == Footer) pos += 4;
                continue;
            }
            int n = BitConverter.ToInt32(data, pos); pos += 4;
            var entries = new List<Entry>();
            for (int i = 0; i < n; i++)
            {
                var clsid = new Guid(data.AsSpan(pos, 16)); pos += 16;
                var (entry, used) = LoadLink(clsid, data, pos);
                if (used <= 0) return cats; // can't tell where the next one starts
                pos += used;
                if (entry != null) entries.Add(entry);
            }
            if (pos + 4 <= data.Length && BitConverter.ToUInt32(data, pos) == Footer) pos += 4;
            cats.Add(new Category(name is { Length: > 0 } && name[0] == '@' ? ResolveResource(name) : name, entries));
        }
        // Start lists the tasks first, then the named categories.
        return cats.OrderBy(c => c.Name == null ? 0 : 1).ToList();
    }

    private static (Entry? entry, int used) LoadLink(Guid clsid, byte[] data, int offset)
    {
        IStream? stream = SHCreateMemStream(data.AsSpan(offset).ToArray(), (uint)(data.Length - offset));
        if (stream == null) return (null, 0);
        object? obj = null;
        try
        {
            obj = Activator.CreateInstance(Type.GetTypeFromCLSID(clsid)!);
            if (obj is not IPersistStream persist) return (null, 0);
            persist.Load(stream);
            var pos = Marshal.AllocHGlobal(8);
            try
            {
                stream.Seek(0, 1 /* STREAM_SEEK_CUR */, pos);
                int used = (int)Marshal.ReadInt64(pos);
                if (obj is not IShellLinkW link) return (null, used);
                var sb = new StringBuilder(1024);
                link.GetPath(sb, sb.Capacity, IntPtr.Zero, 0x4 /* SLGP_RAWPATH */);
                string path = sb.ToString();
                sb.Clear();
                link.GetArguments(sb, sb.Capacity);
                string args = sb.ToString();
                string? title = null;
                if (obj is IPropertyStore props)
                {
                    if (ReadBool(props, SeparatorKey)) return (null, used); // a divider line
                    title = ReadString(props, TitleKey);
                }
                if (string.IsNullOrEmpty(title)) return (null, used);
                return (new Entry(title.StartsWith('@') ? ResolveResource(title) : title, path, args), used);
            }
            finally { Marshal.FreeHGlobal(pos); }
        }
        catch { return (null, 0); }
        finally
        {
            if (obj != null && Marshal.IsComObject(obj)) Marshal.ReleaseComObject(obj);
            Marshal.ReleaseComObject(stream);
        }
    }

    /// <summary>Runs an entry. A packaged app's exe can't be started directly, so a protocol link in its arguments is opened instead.</summary>
    public static void Run(Entry e)
    {
        bool packaged = e.Path.Contains(@"\WindowsApps\", StringComparison.OrdinalIgnoreCase);
        bool uriArgs = Uri.TryCreate(e.Arguments.Trim().Trim('"'), UriKind.Absolute, out var uri) && !uri.IsFile;
        if (packaged && uriArgs)
        {
            Process.Start(new ProcessStartInfo(uri!.OriginalString) { UseShellExecute = true });
            return;
        }
        try { Process.Start(new ProcessStartInfo(Environment.ExpandEnvironmentVariables(e.Path), e.Arguments) { UseShellExecute = true }); }
        catch when (uriArgs) { Process.Start(new ProcessStartInfo(uri!.OriginalString) { UseShellExecute = true }); }
    }

    private static string? ResolveShortcut(string lnk)
    {
        try
        {
            var link = (IShellLinkW)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("00021401-0000-0000-C000-000000000046"))!)!;
            ((IPersistFile)link).Load(lnk, 0);
            var sb = new StringBuilder(1024);
            link.GetPath(sb, sb.Capacity, IntPtr.Zero, 0);
            Marshal.ReleaseComObject(link);
            return sb.Length > 0 ? sb.ToString() : null;
        }
        catch { return null; }
    }

    private static string ResolveResource(string s)
    {
        var sb = new StringBuilder(512);
        return SHLoadIndirectString(s, sb, sb.Capacity, IntPtr.Zero) == 0 ? sb.ToString() : s;
    }

    // --- property store ---------------------------------------------------------------
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    private struct PROPERTYKEY { public Guid fmtid; public uint pid; }

    [StructLayout(LayoutKind.Explicit, Size = 24)]
    private struct PROPVARIANT
    {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(8)] public IntPtr ptr;
        [FieldOffset(8)] public short boolVal;
    }

    private static readonly PROPERTYKEY TitleKey = new() { fmtid = new Guid("F29F85E0-4FF9-1068-AB91-08002B27B3D9"), pid = 2 };
    private static readonly PROPERTYKEY SeparatorKey = new() { fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), pid = 6 };

    private static string? ReadString(IPropertyStore store, PROPERTYKEY key)
    {
        var k = key;
        if (store.GetValue(ref k, out var pv) != 0) return null;
        try { return pv.vt == 31 /* VT_LPWSTR */ ? Marshal.PtrToStringUni(pv.ptr) : null; }
        finally { PropVariantClear(ref pv); }
    }

    private static bool ReadBool(IPropertyStore store, PROPERTYKEY key)
    {
        var k = key;
        if (store.GetValue(ref k, out var pv) != 0) return false;
        try { return pv.vt == 11 /* VT_BOOL */ && pv.boolVal != 0; }
        finally { PropVariantClear(ref pv); }
    }

    [DllImport("ole32.dll")] private static extern int PropVariantClear(ref PROPVARIANT pv);
    [DllImport("shlwapi.dll")] private static extern IStream? SHCreateMemStream(byte[] data, uint size);
    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)] private static extern int SHLoadIndirectString(string src, StringBuilder buf, int size, IntPtr reserved);

    [ComImport, Guid("00000109-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPersistStream
    {
        void GetClassID(out Guid clsid);
        [PreserveSig] int IsDirty();
        void Load(IStream stream);
        void Save(IStream stream, bool clearDirty);
        void GetSizeMax(out long size);
    }

    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        void GetCount(out uint count);
        void GetAt(uint index, out PROPERTYKEY key);
        [PreserveSig] int GetValue(ref PROPERTYKEY key, out PROPVARIANT value);
        void SetValue(ref PROPERTYKEY key, ref PROPVARIANT value);
        void Commit();
    }

    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellLinkW
    {
        void GetPath([MarshalAs(UnmanagedType.LPWStr)] StringBuilder file, int max, IntPtr findData, uint flags);
        void GetIDList(out IntPtr pidl);
        void SetIDList(IntPtr pidl);
        void GetDescription([MarshalAs(UnmanagedType.LPWStr)] StringBuilder name, int max);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string name);
        void GetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] StringBuilder dir, int max);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string dir);
        void GetArguments([MarshalAs(UnmanagedType.LPWStr)] StringBuilder args, int max);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string args);
        void GetHotkey(out short hotkey);
        void SetHotkey(short hotkey);
        void GetShowCmd(out int cmd);
        void SetShowCmd(int cmd);
        void GetIconLocation([MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int max, out int index);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string path, int index);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path, uint reserved);
        void Resolve(IntPtr hwnd, uint flags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string file);
    }
}
