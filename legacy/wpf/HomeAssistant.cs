using System.IO;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Xml.Linq;

namespace TrayLauncher;

/// <summary>
/// Reads and switches Home Assistant entities. Signs in with a PowerShell Export-Clixml
/// credential (Settings.HomeAssistantCredential, default home-assistant.xml in the data folder)
/// whose user name is the Home Assistant address and whose password is a long-lived token.
/// Make one with: Get-Credential | Export-Clixml "$env:USERPROFILE\.traylauncher\home-assistant.xml"
/// </summary>
internal static class HomeAssistant
{
    private static readonly HttpClient Http = new() { Timeout = TimeSpan.FromSeconds(10) };
    private static (string url, string token)? _cred;
    private static string? _configured;

    /// <summary>Set from the settings at startup.</summary>
    public static void Configure(string? credentialFile)
    {
        _configured = string.IsNullOrWhiteSpace(credentialFile) ? null : Environment.ExpandEnvironmentVariables(credentialFile);
        _cred = null;
    }

    public static string CredentialPath => _configured ?? Path.Combine(LauncherConfig.Folder, "home-assistant.xml");

    private static (string url, string token) Credential()
    {
        if (_cred is { } c) return c;
        if (!File.Exists(CredentialPath))
            throw new InvalidOperationException($"No Home Assistant sign-in at {CredentialPath}.");
        var doc = XDocument.Load(CredentialPath);
        XNamespace ns = doc.Root!.Name.Namespace;
        string url = doc.Descendants(ns + "S").First(e => (string?)e.Attribute("N") == "UserName").Value.TrimEnd('/');
        string hex = doc.Descendants(ns + "SS").First(e => (string?)e.Attribute("N") == "Password").Value;
        // ConvertFrom-SecureString's format: hex of the DPAPI-protected UTF-16 text, current user.
        var protectedBytes = Convert.FromHexString(hex);
        string token = Encoding.Unicode.GetString(Unprotect(protectedBytes));
        _cred = (url, token);
        return _cred.Value;
    }

    private static HttpRequestMessage Request(HttpMethod method, string path)
    {
        var (url, token) = Credential();
        var req = new HttpRequestMessage(method, url + path);
        req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
        return req;
    }

    /// <summary>The entity's state ("on", "off", "unavailable"...) and friendly name.</summary>
    public static async Task<(string state, string? name)> GetStateAsync(string entityId)
    {
        using var res = await Http.SendAsync(Request(HttpMethod.Get, $"/api/states/{entityId}"));
        res.EnsureSuccessStatusCode();
        using var doc = JsonDocument.Parse(await res.Content.ReadAsStringAsync());
        string state = doc.RootElement.GetProperty("state").GetString() ?? "unknown";
        string? name = doc.RootElement.TryGetProperty("attributes", out var a) && a.TryGetProperty("friendly_name", out var n) ? n.GetString() : null;
        return (state, name);
    }

    /// <summary>Calls &lt;domain&gt;.&lt;service&gt; on the entity, e.g. switch.turn_on.</summary>
    public static async Task CallAsync(string entityId, string service)
    {
        string domain = entityId.Split('.')[0];
        var req = Request(HttpMethod.Post, $"/api/services/{domain}/{service}");
        req.Content = new StringContent(JsonSerializer.Serialize(new { entity_id = entityId }), Encoding.UTF8, "application/json");
        using var res = await Http.SendAsync(req);
        res.EnsureSuccessStatusCode();
    }

    // --- DPAPI ---------------------------------------------------------------------------
    [StructLayout(LayoutKind.Sequential)]
    private struct DATA_BLOB { public int cbData; public IntPtr pbData; }

    [DllImport("crypt32.dll", SetLastError = true)]
    private static extern bool CryptUnprotectData(ref DATA_BLOB input, IntPtr desc, IntPtr entropy, IntPtr reserved, IntPtr prompt, int flags, ref DATA_BLOB output);

    [DllImport("kernel32.dll")] private static extern IntPtr LocalFree(IntPtr h);

    private static byte[] Unprotect(byte[] data)
    {
        var handle = GCHandle.Alloc(data, GCHandleType.Pinned);
        try
        {
            var input = new DATA_BLOB { cbData = data.Length, pbData = handle.AddrOfPinnedObject() };
            var output = new DATA_BLOB();
            if (!CryptUnprotectData(ref input, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, 0x1 /* UI_FORBIDDEN */, ref output))
                throw new InvalidOperationException("Couldn't decrypt the Home Assistant sign-in (it only opens for the Windows user who made it).");
            var result = new byte[output.cbData];
            Marshal.Copy(output.pbData, result, 0, output.cbData);
            LocalFree(output.pbData);
            return result;
        }
        finally { handle.Free(); }
    }
}
