using System.Windows.Media;

namespace TrayLauncher;

/// <summary>
/// A colour theme: the glass tint behind the flyout, whether text is light or dark, and the
/// accent used for glyph tiles, the pin and focus lines. A null accent follows Windows.
/// </summary>
public sealed record Theme(string Name, bool? IsDark, Color? Tint, byte TintAlpha, Color? Accent)
{
    private static Color C(string hex) => (Color)ColorConverter.ConvertFromString(hex);

    /// <summary>System, Light and Dark keep the Windows look; the rest are named palettes.</summary>
    public static readonly Theme[] All =
    {
        new("System", null, null, 0, null),
        new("Light", false, null, 0, null),
        new("Dark", true, null, 0, null),
        new("Midnight", true, C("#0E1A30"), 0xC8, C("#4CC2FF")),
        new("Graphite", true, C("#1C1C1C"), 0xDC, C("#F5A524")),
        new("Forest", true, C("#0D2417"), 0xC8, C("#4ADE80")),
        new("Plum", true, C("#26142A"), 0xC8, C("#F472B6")),
        new("Nord", true, C("#2E3440"), 0xD0, C("#88C0D0")),
        new("Ink", true, C("#000000"), 0xE8, C("#FF3B30")),
        new("Paper", false, C("#F3ECE2"), 0xD8, C("#C2410C")),
        new("Mint", false, C("#E6F4EC"), 0xD0, C("#047857")),
    };

    public static Theme Find(string name) => All.FirstOrDefault(t => t.Name == name) ?? All[0];

    /// <summary>Named palettes, as opposed to the three that follow Windows.</summary>
    public bool IsPalette => Tint != null;
}

/// <summary>
/// A design style: shape and motion, independent of the colour theme. Fluent is the Windows 11
/// look; Glass is see-through with light edges and a springy grow; Material is tonal, rounder
/// and bouncy; Mono is square, outlined and monospaced with a stepped reveal.
/// </summary>
public sealed record LookStyle(
    string Name,
    int WindowCorner,      // DWMWCP_*: 2 round, 1 square
    double TileRadius,
    double GlyphRadius,
    double TintScale,      // how much of the theme's tint opacity to keep (glass lets more through)
    string Font)
{
    public static readonly LookStyle[] All =
    {
        new("Fluent", 2, 6, 7, 1.0, "Segoe UI Variable Text, Segoe UI"),
        new("Glass", 2, 14, 10, 0.55, "Segoe UI Variable Text, Segoe UI"),
        new("Material", 2, 16, 16, 1.25, "Segoe UI Variable Display, Segoe UI"),
        new("Mono", 1, 0, 0, 1.25, "Cascadia Mono, Consolas, Courier New"),
    };

    public static LookStyle Find(string name) => All.FirstOrDefault(s => s.Name == name) ?? All[0];
}
