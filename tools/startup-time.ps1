# Times a launch: process start to the flyout window being visible (--open), N times, on a demo data folder.
param([string]$Exe = "$PSScriptRoot\..\app\src-tauri\target\release\EdgeLauncher.exe", [string]$Data = "$PSScriptRoot\..\website\demo-data", [int]$Runs = 3)
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class ST {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  public static bool Shown(uint pid) { bool found = false; EnumWindows((h,l)=>{ uint p; GetWindowThreadProcessId(h,out p); var sb=new StringBuilder(64); GetWindowText(h,sb,64);
    if(p==pid && IsWindowVisible(h) && sb.ToString()=="Edge Launcher"){ int c; DwmGetWindowAttribute(h,14,out c,4); if(c==0){ found=true; return false; } } return true; }, IntPtr.Zero); return found; }
}
'@
$Exe = (Resolve-Path $Exe).Path; $Data = (Resolve-Path $Data).Path
for ($i = 1; $i -le $Runs; $i++) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process $Exe -ArgumentList "--data `"$Data`" --open" -PassThru
    while (-not [ST]::Shown([uint32]$p.Id) -and $sw.ElapsedMilliseconds -lt 15000) { Start-Sleep -Milliseconds 5 }
    $shown = $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds 1500
    $p.Refresh()
    "run {0}: visible after {1} ms; working set {2:N0} MB, private {3:N0} MB" -f $i, $shown, ($p.WorkingSet64/1MB), ($p.PrivateMemorySize64/1MB)
    Start-Process $Exe -ArgumentList "--data `"$Data`" --quit" -Wait
    Start-Sleep -Milliseconds 800
}
