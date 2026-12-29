param(
    [string]$ProcessName = "skriv",
    [Parameter(Mandatory = $true)][int]$X,
    [Parameter(Mandatory = $true)][int]$Y
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class SkrivHit {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[SkrivHit]::SetProcessDPIAware() | Out-Null

$p = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no-window"; exit 1 }
$h = $p.MainWindowHandle

$r = New-Object SkrivHit+RECT
[SkrivHit]::GetWindowRect($h, [ref]$r) | Out-Null
$sx = $r.Left + $X
$sy = $r.Top + $Y
$pt = New-Object SkrivHit+POINT
$pt.X = $sx; $pt.Y = $sy
[SkrivHit]::ScreenToClient($h, [ref]$pt) | Out-Null

$client = [IntPtr](($pt.Y -shl 16) -bor ($pt.X -band 0xFFFF))
[SkrivHit]::PostMessage($h, 0x0200, [IntPtr]0, $client) | Out-Null
Start-Sleep -Milliseconds 120

$screen = [IntPtr]((($sy -band 0xFFFF) -shl 16) -bor ($sx -band 0xFFFF))
$code = [SkrivHit]::SendMessage($h, 0x0084, [IntPtr]0, $screen).ToInt64()
$names = @{ 1 = "client"; 2 = "caption"; 8 = "minimize"; 9 = "maximize"; 20 = "close"; 12 = "top" }
if ($names.ContainsKey([int]$code)) { Write-Output $names[[int]$code] } else { Write-Output $code }
