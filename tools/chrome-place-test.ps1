# Opens a throwaway Chrome app window with a temp profile using the given position/size switches,
# reports where Windows actually put it (physical px), then kills only that test process tree.
param([string]$Chrome, [string]$Pos, [string]$Size)
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class CPT {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
  public static string Rect(HashSet<uint> pids) { SetThreadDpiAwarenessContext((IntPtr)(-4)); string res=null; EnumWindows((h,l)=>{ uint p; GetWindowThreadProcessId(h,out p); if(pids.Contains(p) && IsWindowVisible(h)){ RECT r; GetWindowRect(h,out r); if (r.R-r.L > 200) { res=string.Format("({0},{1}) {2}x{3}", r.L,r.T,r.R-r.L,r.B-r.T); return false; } } return true; }, IntPtr.Zero); return res; }
}
'@
$profile = Join-Path $env:TEMP ("chrome-place-test-" + [guid]::NewGuid().ToString('N'))
$args_ = "--user-data-dir=`"$profile`" --no-first-run --no-default-browser-check --new-window --app=about:blank --window-size=`"$Size`" --window-position=`"$Pos`""
$proc = Start-Process $Chrome -ArgumentList $args_ -PassThru
$result = $null
for ($i = 0; $i -lt 40 -and -not $result; $i++) {
    Start-Sleep -Milliseconds 250
    $pids = [System.Collections.Generic.HashSet[uint32]]::new()
    Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like "*$profile*" } | ForEach-Object { [void]$pids.Add([uint32]$_.ProcessId) }
    $result = [CPT]::Rect($pids)
}
Start-Sleep -Milliseconds 500
$pids = [System.Collections.Generic.HashSet[uint32]]::new()
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like "*$profile*" } | ForEach-Object { [void]$pids.Add([uint32]$_.ProcessId) }
$final = [CPT]::Rect($pids)
"requested pos=$Pos size=$Size -> window $final"
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like "*$profile*" } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
Start-Sleep -Milliseconds 800
Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
