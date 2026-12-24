# Starts the app, then checks that a real window opened and that the blue headings were drawn.
param([string]$Exe)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W {
  public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[W]::SetProcessDPIAware() | Out-Null
$full = (Resolve-Path $Exe).Path
$proc = [IO.Path]::GetFileNameWithoutExtension($full)

function Check($name, $argList) {
  if ($argList) { Start-Process $full -ArgumentList $argList } else { Start-Process $full }
  Start-Sleep 12
  $p = @(Get-Process $proc -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 })
  if (-not $p) { throw "$name`: no window is open" }
  $p = $p[0]
  $cmd = (Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)").CommandLine
  $mode = if ($cmd -match "--software") { "software" } else { "opengl" }
  [W]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
  Start-Sleep 2
  $r = New-Object W+R
  [W]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
  $w = $r.Rt - $r.L; $h = $r.B - $r.T
  $bmp = New-Object Drawing.Bitmap $w, $h
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path (Split-Path $full) "window-$proc-$name.png"))
  $blue = 0
  for ($y = 0; $y -lt $h; $y++) { for ($x = 0; $x -lt [Math]::Min($w, 400); $x++) {
    $c = $bmp.GetPixel($x, $y)
    if ($c.R -eq 0 -and $c.G -eq 184 -and $c.B -eq 252) { $blue++ }
  } }
  $mb = [Math]::Round($p.WorkingSet64 / 1MB)
  Write-Output "::notice::$proc $name`: window ${w}x$h, drawn with $mode, $blue blue pixels, $mb MB ram"
  $closed = $p.CloseMainWindow() -and $p.WaitForExit(5000)
  Get-Process $proc -ErrorAction SilentlyContinue | Stop-Process -Force
  if ($h -lt 500) { throw "$name`: that is a message box, not the app window" }
  if ($blue -lt 50) { throw "$name`: the window is empty" }
  if (-not $closed) { throw "$name`: the window did not close" }
}

Check "normal" $null
Check "software" "--software"
