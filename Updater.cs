using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;

namespace TrayLauncher;

/// <summary>
/// Updates from GitHub Releases (mversion/traylauncher), the same way Kite Launcher and
/// MusicIntake do: a daily look at the latest release, the installer downloaded to %TEMP%,
/// checked against the SHA-256 GitHub publishes for it, then run silently.
/// </summary>
internal static class Updater
{
    private const string Owner = "mversion", Repo = "traylauncher";
    public const string ReleasesPage = $"https://github.com/{Owner}/{Repo}/releases";
    private const string LatestApi = $"https://api.github.com/repos/{Owner}/{Repo}/releases/latest";
    private const string DownloadPrefix = $"https://github.com/{Owner}/{Repo}/releases/download/";

    public sealed record Update(Version Version, string Url, string AssetName, long Size, string? Sha256, string Page);

    public static Version Current { get; } = Assembly.GetExecutingAssembly().GetName().Version ?? new Version(0, 0, 0);
    public static string CurrentText => $"{Current.Major}.{Current.Minor}.{Current.Build}";

    private static readonly HttpClient Http = CreateClient();

    private static HttpClient CreateClient()
    {
        var http = new HttpClient { Timeout = TimeSpan.FromSeconds(60) };
        http.DefaultRequestHeaders.UserAgent.ParseAdd($"TrayLauncher/{CurrentText}");
        return http;
    }

    /// <summary>An installed copy has its uninstaller beside it; one run from a build folder doesn't.</summary>
    public static bool IsInstalled => Directory.EnumerateFiles(AppContext.BaseDirectory, "unins*.exe").Any();

    /// <summary>The newer release, or null when up to date, offline or nothing is published yet.</summary>
    public static async Task<Update?> CheckAsync()
    {
        try
        {
            using var res = await Http.GetAsync(LatestApi);
            if (!res.IsSuccessStatusCode) return null;
            using var doc = JsonDocument.Parse(await res.Content.ReadAsStringAsync());
            var root = doc.RootElement;
            string tag = root.GetProperty("tag_name").GetString() ?? "";
            if (!Version.TryParse(tag.TrimStart('v', 'V'), out var version)) return null;
            if (Normalize(version) <= Normalize(Current)) return null;
            foreach (var asset in root.GetProperty("assets").EnumerateArray())
            {
                string name = asset.GetProperty("name").GetString() ?? "";
                if (!name.StartsWith("TrayLauncher-Setup-", StringComparison.OrdinalIgnoreCase) || !name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) continue;
                string digest = asset.TryGetProperty("digest", out var d) ? d.GetString() ?? "" : "";
                return new Update(version, asset.GetProperty("browser_download_url").GetString() ?? "", name,
                    asset.GetProperty("size").GetInt64(),
                    digest.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase) ? digest[7..].ToLowerInvariant() : null,
                    root.TryGetProperty("html_url", out var page) ? page.GetString() ?? ReleasesPage : ReleasesPage);
            }
        }
        catch { /* offline or rate-limited: try again tomorrow */ }
        return null;
    }

    private static Version Normalize(Version v) => new(v.Major, v.Minor, Math.Max(0, v.Build));

    /// <summary>Downloads and verifies the installer, starts it in silent update mode, then the caller quits.</summary>
    public static async Task InstallAsync(Update update)
    {
        if (!update.Url.StartsWith(DownloadPrefix, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException("Unexpected download location; update cancelled.");
        string folder = Path.Combine(Path.GetTempPath(), "TrayLauncherUpdate");
        Directory.CreateDirectory(folder);
        string target = Path.Combine(folder, update.AssetName);
        using (var res = await Http.GetAsync(update.Url, HttpCompletionOption.ResponseHeadersRead))
        {
            res.EnsureSuccessStatusCode();
            await using var file = File.Create(target);
            await res.Content.CopyToAsync(file);
        }
        var bytes = new FileInfo(target);
        if (update.Size > 0 && bytes.Length != update.Size)
        {
            File.Delete(target);
            throw new InvalidOperationException($"The download is incomplete ({bytes.Length:N0} of {update.Size:N0} bytes).");
        }
        if (update.Sha256 != null)
        {
            await using var stream = File.OpenRead(target);
            string hash = Convert.ToHexString(await SHA256.HashDataAsync(stream)).ToLowerInvariant();
            if (hash != update.Sha256)
            {
                stream.Close();
                File.Delete(target);
                throw new InvalidOperationException("The download doesn't match the checksum GitHub published; update cancelled.");
            }
        }
        Process.Start(new ProcessStartInfo(target)
        {
            Arguments = $"/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /UPDATE=1 \"/DIR={AppContext.BaseDirectory.TrimEnd('\\')}\"",
            UseShellExecute = false,
            WorkingDirectory = Path.GetTempPath(),
        });
    }
}
