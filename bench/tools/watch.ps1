# watch.ps1: launches a reader and watches it from outside, as bench/tools/launch.swift does on
# macOS: when its first visible top-level window appears (any process in its tree), and every
# 100 ms its process tree's private working set (Task Manager's Memory), commit and CPU time.
# Ends the tree it started after -Seconds (WM_CLOSE first). Prints one JSON object. Output of
# the root process goes to -Log (our app's trace).
#   bench/tools/watch.ps1 -Exe X -Arguments 'a b' -Seconds 8 [-Log err.txt] [-Env 'K=V;K2=V2']
param([string]$Exe, [string]$Arguments = '', [double]$Seconds = 8, [string]$Log = '', [string]$Env = '', [string]$Cwd = '')
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Watch {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] public struct PE32 { public uint dwSize, cntUsage, th32ProcessID; public IntPtr th32DefaultHeapID; public uint th32ModuleID, cntThreads, th32ParentProcessID; public int pcPriClassBase; public uint dwFlags; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile; }
  [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(uint f, uint p);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, EntryPoint = "Process32FirstW")] static extern bool Process32First(IntPtr s, ref PE32 e);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, EntryPoint = "Process32NextW")] static extern bool Process32Next(IntPtr s, ref PE32 e);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, uint pid);
  [DllImport("kernel32.dll")] static extern bool GetProcessTimes(IntPtr h, out long c, out long e, out long k, out long u);
  [StructLayout(LayoutKind.Sequential)] public struct PMC2 { public uint cb, PageFaultCount; public UIntPtr PeakWorkingSetSize, WorkingSetSize, QuotaPeakPagedPoolUsage, QuotaPagedPoolUsage, QuotaPeakNonPagedPoolUsage, QuotaNonPagedPoolUsage, PagefileUsage, PeakPagefileUsage, PrivateUsage, PrivateWorkingSetSize; public ulong SharedCommitUsage; }
  [DllImport("psapi.dll")] static extern bool GetProcessMemoryInfo(IntPtr h, ref PMC2 c, uint cb);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int n);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static HashSet<uint> Tree(uint root) {
    var parent = new Dictionary<uint, uint>();
    IntPtr s = CreateToolhelp32Snapshot(2, 0);
    var e = new PE32(); e.dwSize = (uint)Marshal.SizeOf(typeof(PE32));
    if (Process32First(s, ref e)) do { parent[e.th32ProcessID] = e.th32ParentProcessID; } while (Process32Next(s, ref e));
    CloseHandle(s);
    var tree = new HashSet<uint> { root }; bool grew = true;
    while (grew) { grew = false; foreach (var kv in parent) if (!tree.Contains(kv.Key) && tree.Contains(kv.Value) && kv.Key != kv.Value) { tree.Add(kv.Key); grew = true; } }
    return tree;
  }
  // private working set MB, commit MB, cpu ms, over the tree
  public static double[] Sample(HashSet<uint> tree) {
    double pws = 0, commit = 0, cpu = 0;
    foreach (var pid in tree) {
      IntPtr h = OpenProcess(0x1000 | 0x0400, false, pid); if (h == IntPtr.Zero) continue;
      var c = new PMC2(); c.cb = (uint)Marshal.SizeOf(typeof(PMC2));
      if (GetProcessMemoryInfo(h, ref c, c.cb)) { pws += (double)c.PrivateWorkingSetSize.ToUInt64(); commit += (double)c.PrivateUsage.ToUInt64(); }
      long cr, ex, k, u; if (GetProcessTimes(h, out cr, out ex, out k, out u)) cpu += (k + u) / 10000.0;
      CloseHandle(h);
    }
    return new double[] { pws / 1048576.0, commit / 1048576.0, cpu };
  }
  public static List<IntPtr> Windows(HashSet<uint> tree) {
    var found = new List<IntPtr>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (tree.Contains(p) && IsWindowVisible(h) && GetWindow(h, 4) == IntPtr.Zero) {
        int cloaked; DwmGetWindowAttribute(h, 14, out cloaked, 4); RECT r; GetWindowRect(h, out r);
        if (cloaked == 0 && r.R - r.L > 200 && r.B - r.T > 150) found.Add(h); }
      return true; }, IntPtr.Zero);
    return found;
  }
  public static void Close(List<IntPtr> ws) { foreach (var h in ws) PostMessage(h, 0x0010, IntPtr.Zero, IntPtr.Zero); }
}
"@
$psi = New-Object System.Diagnostics.ProcessStartInfo $Exe, $Arguments
$psi.UseShellExecute = $false
if ($Cwd) { $psi.WorkingDirectory = $Cwd }
if ($Log) { $psi.RedirectStandardError = $true; $psi.RedirectStandardOutput = $true }
foreach ($kv in ($Env -split ';' | Where-Object { $_ })) { $k, $v = $kv -split '=', 2; $psi.EnvironmentVariables[$k] = $v }
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$p = [System.Diagnostics.Process]::Start($psi)
if ($Log) {
  $errTask = $p.StandardError.ReadToEndAsync(); $outTask = $p.StandardOutput.ReadToEndAsync()
}
$root = [uint32]$p.Id
if ($env:WATCH_DEBUG) { [Console]::Error.WriteLine("seconds=$Seconds exe=$Exe args=$Arguments log=$Log env=$Env started_ms=" + $sw.Elapsed.TotalMilliseconds) }
$window = $null; $series = New-Object System.Collections.Generic.List[object]
$peak = 0; $peakCommit = 0; $lastCpu = 0; $busyUntil = 0; $nextSample = 0; $tree = [Watch]::Tree($root)
while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
  $t = $sw.Elapsed.TotalMilliseconds
  if ($null -eq $window) {
    $tree = [Watch]::Tree($root)
    if (([Watch]::Windows($tree)).Count -gt 0) { $window = $t }
  }
  if ($t -ge $nextSample) {
    $tree = [Watch]::Tree($root)
    $s = [Watch]::Sample($tree)
    $peak = [math]::Max($peak, $s[0]); $peakCommit = [math]::Max($peakCommit, $s[1])
    # Busy: more than 10% of a core in the last 100 ms.
    if ($s[2] - $lastCpu -gt 10) { $busyUntil = $t }
    $lastCpu = $s[2]
    $series.Add(@([math]::Round($t), [math]::Round($s[0], 1), [math]::Round($s[1], 1), [math]::Round($s[2])))
    $nextSample = $t + 100
  }
  Start-Sleep -Milliseconds 10
}
$end = [Watch]::Sample($tree)
$procs = @($tree | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).ProcessName } | Sort-Object -Unique)
# Cleanup ends only what this run started; a process that already left is fine.
$ErrorActionPreference = 'Continue'
[Watch]::Close([Watch]::Windows($tree))
if (-not $p.WaitForExit(5000)) { & taskkill.exe /PID $root /T /F 2>&1 | Out-Null }
foreach ($pid2 in $tree) { if ($pid2 -ne $root) { Stop-Process -Id $pid2 -Force -ErrorAction SilentlyContinue } }
if ($Log) { [void]$p.WaitForExit(3000); ($errTask.Result + $outTask.Result) | Out-File -Encoding utf8 $Log }
@{ window = $window; settled = $busyUntil; pws_end = [math]::Round($end[0], 1); commit_end = [math]::Round($end[1], 1); pws_peak = [math]::Round($peak, 1); commit_peak = [math]::Round($peakCommit, 1); cpu_ms = [math]::Round($end[2]); procs = $procs; nprocs = $tree.Count; series = $series } | ConvertTo-Json -Compress -Depth 4
