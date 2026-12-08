# Opens the flyout once per theme (--theme X --open), screen-grabs it as composed (acrylic included)
# and lays the shots out on one labelled contact sheet.
# Each entry is "Theme" or "Style/Theme", e.g. 'Glass/Midnight'.
param([string[]]$Themes, [string]$Out, [string]$Exe = "$PSScriptRoot\..\app\src-tauri\target\release\EdgeLauncher.exe")
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class TS {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
  public static RECT Find(uint pid) { SetThreadDpiAwarenessContext((IntPtr)(-4)); RECT res = new RECT(); EnumWindows((h,l)=>{ uint p; GetWindowThreadProcessId(h,out p); var sb=new StringBuilder(64); GetWindowText(h,sb,64); if(p==pid && IsWindowVisible(h) && sb.ToString()=="Edge Launcher"){ GetWindowRect(h,out res); return false; } return true; }, IntPtr.Zero); return res; }
}
'@
[TS]::SetThreadDpiAwarenessContext([IntPtr]-4) | Out-Null
$shots = @()
foreach ($t in $Themes) {
    Stop-Process -Name EdgeLauncher -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 600
    $style, $theme = if ($t.Contains('/')) { $t.Split('/') } else { 'Fluent', $t }
    $p = Start-Process $Exe -ArgumentList "--style $style --theme $theme --open" -PassThru
    Start-Sleep -Milliseconds 1800
    $r = [TS]::Find([uint32]$p.Id)
    $w = $r.R - $r.L; $h = $r.B - $r.T
    if ($w -le 0) { "no window for $t"; continue }
    $bmp = New-Object System.Drawing.Bitmap ($w + 24), ($h + 24)
    [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($r.L - 12, $r.T - 12, 0, 0, $bmp.Size)
    $shots += [pscustomobject]@{ Name = $t; Bmp = $bmp }
}
Stop-Process -Name EdgeLauncher -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 600
# Through Explorer, so the everyday instance isn't a child of this shell: started from a
# Claude session it would be closed along with Claude's process tree (e.g. on an app update).
explorer.exe (Resolve-Path $Exe).Path
$cols = 4; $scale = 0.5
$tw = [int]($shots[0].Bmp.Width * $scale); $th = [int]($shots[0].Bmp.Height * $scale)
$rows = [math]::Ceiling($shots.Count / $cols)
$sheet = New-Object System.Drawing.Bitmap ($cols * ($tw + 10)), ($rows * ($th + 34))
$g = [System.Drawing.Graphics]::FromImage($sheet)
$g.Clear([System.Drawing.Color]::FromArgb(255, 245, 245, 245))
$g.InterpolationMode = 'HighQualityBicubic'
$font = New-Object System.Drawing.Font 'Segoe UI Semibold', 13
for ($i = 0; $i -lt $shots.Count; $i++) {
    $x = ($i % $cols) * ($tw + 10); $y = [math]::Floor($i / $cols) * ($th + 34)
    $g.DrawString($shots[$i].Name, $font, [System.Drawing.Brushes]::Black, $x + 4, $y + 6)
    $g.DrawImage($shots[$i].Bmp, $x, $y + 30, $tw, $th)
}
$sheet.Save($Out)
"$($shots.Count) themes -> $Out"
