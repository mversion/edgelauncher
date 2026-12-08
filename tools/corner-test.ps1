# Moves the real cursor into points, waits, and reports whether the flyout is showing and where.
# Usage: corner-test.ps1 -Points "-1,1740;4919,2154" [-Wait 700]
param([string]$Points, [string]$Steps, [int]$Wait = 700, [string]$Away = '1920,900')
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class CT {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(int f, int x, int y, int d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out PT p);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
  [StructLayout(LayoutKind.Sequential)] public struct PT { public int X,Y; }
  public static string Flyout(uint pid) {
    string res = "hidden";
    EnumWindows((h,l)=>{ uint p; GetWindowThreadProcessId(h,out p); var sb=new StringBuilder(64); GetWindowText(h,sb,64);
      if(p==pid && sb.ToString()=="Edge Launcher" && IsWindowVisible(h)){ RECT r; GetWindowRect(h,out r); int cloaked; DwmGetWindowAttribute(h,14,out cloaked,4);
        res = string.Format("SHOWN ({0},{1})-({2},{3}){4}", r.L,r.T,r.R,r.B, cloaked!=0?" CLOAKED":""); return false; } return true; }, IntPtr.Zero);
    return res; }
}
'@
[CT]::SetThreadDpiAwarenessContext([IntPtr]-4) | Out-Null
$pid_ = [uint32](Get-Process EdgeLauncher | Select-Object -First 1).Id
function Go($pt) { $x, $y = $pt.Split(',') | ForEach-Object { [int]$_ }; [CT]::SetCursorPos($x, $y) | Out-Null; $p = New-Object CT+PT; [CT]::GetCursorPos([ref]$p) | Out-Null; "cursor ($($p.X),$($p.Y))" }
if ($Steps) {
    # Each step: "x,y" moves there, "click@x,y" moves and left-clicks; reports after $Wait ms.
    foreach ($step in $Steps.Split(';')) {
        # optional per-step wait: "x,y/380"
        $s, $ms = $step.Split('/')
        $ms = if ($ms) { [int]$ms } else { $Wait }
        if ($s.StartsWith('click@')) {
            Go $s.Substring(6) | Out-Null
            Start-Sleep -Milliseconds 150
            [CT]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); [CT]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
        }
        else { Go $s | Out-Null }
        Start-Sleep -Milliseconds $ms
        "{0,-20} {1}" -f $step, [CT]::Flyout($pid_)
    }
    return
}
foreach ($pt in $Points.Split(';')) {
    "-> $pt : $(Go $pt)"
    Start-Sleep -Milliseconds $Wait
    "   after ${Wait}ms: $([CT]::Flyout($pid_))"
    "   away: $(Go $Away)"
    Start-Sleep -Milliseconds 900
    "   after leaving: $([CT]::Flyout($pid_))"
}
