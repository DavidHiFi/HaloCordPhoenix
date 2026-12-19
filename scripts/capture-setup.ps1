#Requires -Version 5.1
# Capture the actual EXE on a disposable runner. Never capture the whole desktop.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$OutputDir)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Hosted Windows test only' }
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class SetupWindow {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
}
"@
foreach ($screen in 'first','channels') {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $params=@{FilePath=$Setup;PassThru=$true}
    if ($screen -eq 'channels') { $params.ArgumentList='--check-updates' }
    $app=Start-Process @params
    try {
        $rect=New-Object SetupWindow+Rect
        $window=[IntPtr]::Zero
        while (!$app.HasExited -and $timer.ElapsedMilliseconds -lt 12000) {
            Start-Sleep -Milliseconds 50
            $app.Refresh()
            $candidate=$app.MainWindowHandle
            if (!$candidate -or !$app.Responding -or
                ![SetupWindow]::GetWindowRect($candidate,[ref]$rect) -or
                ($rect.Right-$rect.Left) -lt 500 -or ($rect.Bottom-$rect.Top) -lt 320) { continue }
            $elapsed=$timer.ElapsedMilliseconds
            Start-Sleep -Milliseconds 500
            $app.Refresh()
            if ($app.MainWindowHandle -eq $candidate -and [SetupWindow]::GetWindowRect($candidate,[ref]$rect)) {
                $window=$candidate
                break
            }
        }
        if (!$window) { throw "Missing $screen window (exited=$($app.HasExited))" }
        "$screen window after $elapsed ms, working set $($app.WorkingSet64) bytes"
        $bmp=[Drawing.Bitmap]::new(($rect.Right-$rect.Left),($rect.Bottom-$rect.Top))
        try {
            $g=[Drawing.Graphics]::FromImage($bmp)
            try {
                $dc=$g.GetHdc()
                try {
                    if (![SetupWindow]::PrintWindow($window,$dc,2)) { throw 'Could not capture Setup' }
                } finally { $g.ReleaseHdc($dc) }
            } finally { $g.Dispose() }
            $bmp.Save((Join-Path $OutputDir "$screen.png"),[Drawing.Imaging.ImageFormat]::Png)
        } finally { $bmp.Dispose() }
    } finally {
        if (!$app.HasExited) {
            [void]$app.CloseMainWindow()
            if (!$app.WaitForExit(5000)) { $app.Kill(); throw 'Setup did not close' }
        }
        $app.Dispose()
    }
}
