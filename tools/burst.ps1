# Launches the flyout and captures the open animation frame by frame into a contact sheet.
param([string]$Exe, [string]$Out, [int]$X = 3110, [int]$Y = 1580, [int]$W = 650, [int]$H = 540, [int]$Frames = 24)
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public static class DpiB { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }'
[DpiB]::SetProcessDPIAware() | Out-Null
$shots = New-Object System.Collections.Generic.List[object]
$times = New-Object System.Collections.Generic.List[double]
$sw = [Diagnostics.Stopwatch]::StartNew()
Start-Process $Exe -ArgumentList '--open'
while ($shots.Count -lt $Frames -and $sw.ElapsedMilliseconds -lt 8000) {
    $bmp = New-Object System.Drawing.Bitmap $W, $H
    [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($X, $Y, 0, 0, $bmp.Size)
    # skip frames until something other than the background appears
    if ($shots.Count -eq 0) {
        $c = $bmp.GetPixel(320, 270)
        if ($c.R -gt 200 -and $c.G -gt 200) { $bmp.Dispose(); continue }
    }
    $shots.Add($bmp); $times.Add($sw.Elapsed.TotalMilliseconds)
}
$cols = 6; $tw = [int]($W / 3); $th = [int]($H / 3)
$rows = [math]::Ceiling($shots.Count / $cols)
$sheet = New-Object System.Drawing.Bitmap ($cols * $tw), ($rows * ($th + 14))
$g = [System.Drawing.Graphics]::FromImage($sheet); $g.Clear([System.Drawing.Color]::White)
$font = New-Object System.Drawing.Font 'Segoe UI', 8
for ($i = 0; $i -lt $shots.Count; $i++) {
    $cx = ($i % $cols) * $tw; $cy = [math]::Floor($i / $cols) * ($th + 14)
    $g.DrawImage($shots[$i], $cx, $cy + 14, $tw, $th)
    $g.DrawString(("{0}: +{1:0}ms" -f $i, ($times[$i] - $times[0])), $font, [System.Drawing.Brushes]::Black, $cx + 2, $cy)
}
$sheet.Save($Out)
"$($shots.Count) frames -> $Out"
