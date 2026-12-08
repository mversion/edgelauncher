# Records a screen region continuously while an app opens its flyout (e.g. --bench 1), then lays
# out the frames from the first change onwards on a contact sheet, to look for flicker.
param([string]$Exe, [string]$ExeArgs, [string]$Out, [int]$X = 3180, [int]$Y = 1340, [int]$W = 660, [int]$H = 760, [int]$Seconds = 5, [int]$Show = 18, [int]$ProbeX = 60, [int]$ProbeY = 50)
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public static class DpiF { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }'
[DpiF]::SetProcessDPIAware() | Out-Null
$frames = New-Object System.Collections.Generic.List[object]
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process $Exe -ArgumentList $ExeArgs -PassThru
while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
    $bmp = New-Object System.Drawing.Bitmap $W, $H
    [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($X, $Y, 0, 0, $bmp.Size)
    $frames.Add([pscustomobject]@{ T = $sw.Elapsed.TotalMilliseconds; B = $bmp })
}
# first frame where the probe point (inside the flyout, e.g. its search box) changes brightness by
# a lot; a moving video elsewhere in the region doesn't count
function Lum($b) { $c = $b.GetPixel($ProbeX, $ProbeY); 0.3 * $c.R + 0.59 * $c.G + 0.11 * $c.B }
$base = Lum $frames[0].B
$start = 0; for ($k = 1; $k -lt $frames.Count; $k++) { if ([Math]::Abs((Lum $frames[$k].B) - $base) -gt 40) { $start = [Math]::Max(0, $k - 2); break } }
$pick = $frames | Select-Object -Skip $start -First $Show
$cols = 6; $tw = [int]($W / 3); $th = [int]($H / 3)
$sheet = New-Object System.Drawing.Bitmap ($cols * $tw), ([Math]::Ceiling($pick.Count / $cols) * ($th + 14))
$g = [System.Drawing.Graphics]::FromImage($sheet); $g.Clear([System.Drawing.Color]::White)
$font = New-Object System.Drawing.Font 'Segoe UI', 8
for ($i = 0; $i -lt $pick.Count; $i++) {
    $cx = ($i % $cols) * $tw; $cy = [Math]::Floor($i / $cols) * ($th + 14)
    $g.DrawImage($pick[$i].B, $cx, $cy + 14, $tw, $th)
    $g.DrawString(("{0}: +{1:0} ms" -f $i, ($pick[$i].T - $pick[0].T)), $font, [System.Drawing.Brushes]::Black, $cx + 2, $cy)
}
$sheet.Save($Out)
"{0} frames in {1}s (~{2:0} ms apart); sheet from frame {3} -> {4}" -f $frames.Count, $Seconds, ($Seconds * 1000 / $frames.Count), $start, $Out
if (-not $p.HasExited) { $p.WaitForExit(8000) | Out-Null }
