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
        while (!$app.MainWindowHandle -and !$app.HasExited -and $timer.ElapsedMilliseconds -lt 12000) {
            Start-Sleep -Milliseconds 50
            $app.Refresh()
        }
        $window=$app.MainWindowHandle
        if (!$window -or !$app.Responding) { throw "Missing $screen window" }
        "$screen window after $($timer.ElapsedMilliseconds) ms, working set $($app.WorkingSet64) bytes"
        Start-Sleep -Milliseconds 500
        $rect=New-Object SetupWindow+Rect
        if (![SetupWindow]::GetWindowRect($window,[ref]$rect)) { throw 'Missing window bounds' }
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
