using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace TrayLauncher;

/// <summary>Loads item icons: a custom image file, else the shell's large icon for the target.</summary>
internal static class IconLoader
{
    private const int Size = 64;
    private static readonly Dictionary<string, ImageSource?> Cache = new(StringComparer.OrdinalIgnoreCase);

    public static ImageSource? Load(LauncherItem item)
    {
        if (!string.IsNullOrEmpty(item.Icon)) return FromFile(item.Icon) ?? ForTarget(item);
        return ForTarget(item);
    }

    private static ImageSource? ForTarget(LauncherItem item) =>
        item.Kind == ItemKind.App && !string.IsNullOrWhiteSpace(item.Target) ? Shell(ResolvePath(item.Target)) : null;

    /// <summary>Expands env vars and resolves bare exe names (notepad.exe, wt.exe) via PATH and App Paths.</summary>
    public static string ResolvePath(string target)
    {
        string p = Environment.ExpandEnvironmentVariables(target.Trim().Trim('"'));
        if (Path.IsPathRooted(p) || p.Contains("://")) return p;
        foreach (var dir in (Environment.GetEnvironmentVariable("PATH") ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            try
            {
                string c = Path.Combine(dir, p);
                if (File.Exists(c)) return c;
            }
            catch (ArgumentException) { }
        }
        using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey($@"Software\Microsoft\Windows\CurrentVersion\App Paths\{p}")
                     ?? Microsoft.Win32.Registry.LocalMachine.OpenSubKey($@"Software\Microsoft\Windows\CurrentVersion\App Paths\{p}");
        return key?.GetValue(null) as string ?? p;
    }

    public static ImageSource? FromFile(string path)
    {
        path = Environment.ExpandEnvironmentVariables(path);
        if (Cache.TryGetValue("f:" + path, out var hit)) return hit;
        ImageSource? img = null;
        try
        {
            string ext = Path.GetExtension(path).ToLowerInvariant();
            if (ext is ".png" or ".jpg" or ".jpeg" or ".bmp" or ".gif" && File.Exists(path))
            {
                var bmp = new BitmapImage();
                bmp.BeginInit();
                bmp.CacheOption = BitmapCacheOption.OnLoad;
                bmp.DecodePixelWidth = 96;
                bmp.UriSource = new Uri(path);
                bmp.EndInit();
                bmp.Freeze();
                img = bmp;
            }
            else img = Shell(path);
        }
        catch { img = null; }
        Cache["f:" + path] = img;
        return img;
    }

    public static ImageSource? Shell(string path)
    {
        if (Cache.TryGetValue(path, out var hit)) return hit;
        ImageSource? result = null;
        // shell:AppsFolder\<AUMID> is how Store/packaged apps (Claude, Terminal) are addressed.
        if (File.Exists(path) || Directory.Exists(path) || path.StartsWith("shell:", StringComparison.OrdinalIgnoreCase))
        {
            try
            {
                var iid = typeof(IShellItemImageFactory).GUID;
                if (SHCreateItemFromParsingName(path, IntPtr.Zero, ref iid, out var factory) == 0)
                {
                    // ICONONLY avoids document thumbnails; BIGGERSIZEOK lets the shell pick its best large icon.
                    if (factory.GetImage(new SIZE { cx = Size, cy = Size }, 0x4 | 0x1, out var hbmp) == 0)
                    {
                        var src = Imaging.CreateBitmapSourceFromHBitmap(hbmp, IntPtr.Zero, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
                        DeleteObject(hbmp);
                        result = Premultiply(src);
                    }
                    Marshal.ReleaseComObject(factory);
                }
            }
            catch { result = null; }
        }
        Cache[path] = result;
        return result;
    }

    // HBITMAPs from the shell carry premultiplied alpha; WPF reads them as straight alpha,
    // which gives icons a dark fringe. Re-wrapping as Pbgra32 fixes that.
    private static BitmapSource Premultiply(BitmapSource src)
    {
        if (src.Format != PixelFormats.Bgra32)
        {
            src.Freeze();
            return src;
        }
        int stride = src.PixelWidth * 4;
        var px = new byte[stride * src.PixelHeight];
        src.CopyPixels(px, stride, 0);
        var bmp = BitmapSource.Create(src.PixelWidth, src.PixelHeight, 96, 96, PixelFormats.Pbgra32, null, px, stride);
        bmp.Freeze();
        return bmp;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct SIZE { public int cx, cy; }

    [ComImport, Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItemImageFactory
    {
        [PreserveSig] int GetImage(SIZE size, int flags, out IntPtr phbm);
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = true)]
    private static extern int SHCreateItemFromParsingName(string path, IntPtr pbc, ref Guid riid, out IShellItemImageFactory item);

    [DllImport("gdi32.dll")] private static extern bool DeleteObject(IntPtr h);
}
