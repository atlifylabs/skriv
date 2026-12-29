param(
    [string]$ProcessName = "skriv",
    [Parameter(Mandatory = $true)][int]$X,
    [Parameter(Mandatory = $true)][int]$Y,
    [switch]$MoveOnly
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class SkrivClick {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[SkrivClick]::SetProcessDPIAware() | Out-Null

$p = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no-window"; exit 1 }
$h = $p.MainWindowHandle

$r = New-Object SkrivClick+RECT
[SkrivClick]::GetWindowRect($h, [ref]$r) | Out-Null
$pt = New-Object SkrivClick+POINT
$pt.X = $r.Left + $X
$pt.Y = $r.Top + $Y
[SkrivClick]::ScreenToClient($h, [ref]$pt) | Out-Null
$l = [IntPtr](($pt.Y -shl 16) -bor ($pt.X -band 0xFFFF))

$WM_MOUSEMOVE = 0x0200; $WM_LBUTTONDOWN = 0x0201; $WM_LBUTTONUP = 0x0202
[SkrivClick]::PostMessage($h, $WM_MOUSEMOVE, [IntPtr]0, $l) | Out-Null
Start-Sleep -Milliseconds 60
if (-not $MoveOnly) {
    [SkrivClick]::PostMessage($h, $WM_LBUTTONDOWN, [IntPtr]1, $l) | Out-Null
    Start-Sleep -Milliseconds 40
    [SkrivClick]::PostMessage($h, $WM_LBUTTONUP, [IntPtr]0, $l) | Out-Null
}
Write-Output "client $($pt.X),$($pt.Y)"
