# Memory of a process plus every process under it (a Tauri app's WebView2 helpers count too).
param([int]$ProcessId)
$all = Get-CimInstance Win32_Process
$ids = [System.Collections.Generic.List[uint32]]::new(); $ids.Add([uint32]$ProcessId)
for ($i = 0; $i -lt $ids.Count; $i++) { $all | Where-Object { $_.ParentProcessId -eq $ids[$i] } | ForEach-Object { $ids.Add([uint32]$_.ProcessId) } }
$rows = foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $p } }
$rows | ForEach-Object { "  {0,-22} {1,6:N1} MB working set  {2,6:N1} MB private" -f $_.ProcessName, ($_.WorkingSet64/1MB), ($_.PrivateMemorySize64/1MB) }
"  {0,-22} {1,6:N1} MB working set  {2,6:N1} MB private  ({3} processes)" -f 'TOTAL', (($rows | Measure-Object WorkingSet64 -Sum).Sum/1MB), (($rows | Measure-Object PrivateMemorySize64 -Sum).Sum/1MB), $rows.Count
