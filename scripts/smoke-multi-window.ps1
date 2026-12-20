#requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string] $Exe,
    [Diagnostics.Process] $Primary
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted') {
    throw 'Run this smoke test on a disposable GitHub-hosted Windows runner.'
}

$launcherFile = Get-Item -LiteralPath $Exe
if ($launcherFile -isnot [IO.FileInfo] -or $launcherFile.Extension -ine '.exe') {
    throw 'Specify a built Windows launcher executable.'
}
$launcherPath = $launcherFile.FullName
$localAppData = [IO.Directory]::CreateTempSubdirectory('halocord-second-client-').FullName
$profile = Join-Path $localAppData 'HaloCordProfiles\Secondary'
$data = Join-Path $profile 'Data'
$marker = Join-Path $profile 'browser'
$browserNames = @{ edge = 'msedge.exe'; chrome = 'chrome.exe'; brave = 'brave.exe'; helium = 'chrome.exe' }
$ownedProcesses = [Collections.Generic.List[Diagnostics.Process]]::new()
$profileArg = '(?:^|\s)"?' + [regex]::Escape("--user-data-dir=$data") + '"?(?=\s|$)'
$appArg = '(?:^|\s)"?--app=https://discord\.com/channels/@me"?(?=\s|$)'

function Start-OwnedProcess([Diagnostics.ProcessStartInfo] $Info) {
    $Info.UseShellExecute = $false
    $Info.CreateNoWindow = $true
    $process = [Diagnostics.Process]::Start($Info)
    $ownedProcesses.Add($process)
    return $process
}

function Start-Launcher([switch] $Prepare) {
    $info = [Diagnostics.ProcessStartInfo]::new($launcherPath)
    $info.Environment['LOCALAPPDATA'] = $localAppData
    $info.RedirectStandardError = $true
    if ($Prepare) {
        $info.ArgumentList.Add('--prepare')
    }
    $process = Start-OwnedProcess $info
    return @{ Process = $process; ErrorText = $process.StandardError.ReadToEndAsync() }
}

function Assert-LauncherExit($Launch, [string] $Step, [int] $Expected = 0) {
    if (-not $Launch.Process.WaitForExit(15000)) {
        throw "$Step timed out."
    }
    if ($Launch.Process.ExitCode -ne $Expected) {
        throw "$Step returned exit code $($Launch.Process.ExitCode), expected $Expected."
    }
    if ($Expected -eq 1 -and
        (-not $Launch.ErrorText.Wait(2000) -or
         $Launch.ErrorText.Result.Trim() -cne 'The second client is already open or starting. Check the taskbar.')) {
        throw 'The second launch failed without the expected profile-in-use diagnostic.'
    }
}

function Wait-AppWindow([Diagnostics.Process] $Launcher, [string] $BrowserName) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $browser = $null
    while ($clock.Elapsed.TotalSeconds -lt 30) {
        if ($Launcher.HasExited) {
            throw "Launcher exited before a browser window appeared (exit code $($Launcher.ExitCode))."
        }
        if ($null -eq $browser) {
            $children = @(Get-CimInstance -ClassName Win32_Process -OperationTimeoutSec 5 -Filter (
                "ParentProcessId = $($Launcher.Id) AND Name = '$BrowserName'"
            ) | Where-Object { $_.CreationDate -ge $Launcher.StartTime })
            if ($children.Count -gt 1) {
                throw 'The launcher started multiple browser processes directly.'
            }
            if ($children.Count -eq 1) {
                $child = $children[0]
                $browser = [Diagnostics.Process]::GetProcessById($child.ProcessId)
                # Retain the OS handle so the browser exit code stays available after it closes.
                $null = $browser.Handle
                $ownedProcesses.Add($browser)
                if ($child.CommandLine -cnotmatch $profileArg -or $child.CommandLine -cnotmatch $appArg) {
                    throw 'The browser command line did not contain the isolated profile and Discord app URL.'
                }
            }
        }
        if ($null -ne $browser) {
            $browser.Refresh()
            if ($browser.HasExited) {
                throw "Browser exited before its window appeared (exit code $($browser.ExitCode))."
            }
            if ($browser.MainWindowHandle -ne [IntPtr]::Zero) {
                return $browser
            }
        }
        Start-Sleep -Milliseconds 250
    }
    throw 'No visible window appeared for the isolated browser.'
}

function Write-PageEvidence([Diagnostics.Process] $Browser, [IntPtr] $Window) {
    # UI Automation providers can block. Keep read-only inspection in a worker with a deadline.
    $probeCode = @'
$ErrorActionPreference = 'Stop'
try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $root = [Windows.Automation.AutomationElement]::FromHandle([IntPtr]([long]$env:SECOND_CLIENT_SMOKE_WINDOW))
    if ($root.Current.ProcessId -ne [int]$env:SECOND_CLIENT_SMOKE_BROWSER) { exit 2 }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $scope = [Windows.Automation.TreeScope]::Descendants
        $name = [Windows.Automation.AutomationElement]::NameProperty
        $heading = [Windows.Automation.PropertyCondition]::new($name, 'Welcome back!')
        $login = [Windows.Automation.PropertyCondition]::new(
            $name, 'Log In', [Windows.Automation.PropertyConditionFlags]::IgnoreCase
        )
        if ($root.FindFirst($scope, $heading) -and $root.FindFirst($scope, $login)) { exit 0 }
        Start-Sleep -Milliseconds 500
    } while ($clock.Elapsed.TotalSeconds -lt 12)
    exit 1
} catch {
    exit 2
}
'@
    $info = [Diagnostics.ProcessStartInfo]::new((Join-Path $PSHOME 'pwsh.exe'))
    foreach ($argument in @('-NoLogo', '-NoProfile', '-NonInteractive', '-EncodedCommand')) {
        $info.ArgumentList.Add($argument)
    }
    $info.ArgumentList.Add([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($probeCode)))
    $info.Environment['SECOND_CLIENT_SMOKE_WINDOW'] = $Window.ToInt64().ToString()
    $info.Environment['SECOND_CLIENT_SMOKE_BROWSER'] = $Browser.Id.ToString()
    $probe = Start-OwnedProcess $info
    if (-not $probe.WaitForExit(16000)) {
        Write-Warning 'Signed-out controls could not be confirmed before the UI Automation deadline.'
    } elseif ($probe.ExitCode -eq 0) {
        Write-Host 'Page evidence: Discord signed-out controls observed.'
    } else {
        Write-Warning 'Signed-out controls were unavailable through UI Automation.'
    }
    $Browser.Refresh()
    if ($Browser.MainWindowTitle -match '^Discord(?:\s*[|–—-]|$)') {
        Write-Host 'Page evidence: Discord window title observed.'
    } else {
        Write-Warning 'Discord did not appear in the window title before the page check ended.'
    }
}

try {
    if (Test-Path -LiteralPath $profile) {
        throw 'The second-client profile must be fresh.'
    }
    $originalMarker = $null
    $originalWriteTime = $null
    foreach ($attempt in 1..2) {
        $prepare = Start-Launcher -Prepare
        Assert-LauncherExit $prepare "Prepare $attempt"
        $browserId = [IO.File]::ReadAllText($marker)
        $markerWriteTime = [IO.File]::GetLastWriteTimeUtc($marker)
        if (-not $browserNames.ContainsKey($browserId) -or -not [IO.Directory]::Exists($data)) {
            throw 'Prepare did not create a supported browser marker and a profile directory.'
        }
        if ($attempt -eq 1) {
            $originalMarker = $browserId
            $originalWriteTime = $markerWriteTime
        } elseif ($browserId -cne $originalMarker -or $markerWriteTime -ne $originalWriteTime) {
            throw 'The second prepare replaced the persistent browser marker.'
        }

        $launch = Start-Launcher
        $browser = Wait-AppWindow $launch.Process $browserNames[$browserId]
        $window = $browser.MainWindowHandle
        $duplicate = Start-Launcher
        Assert-LauncherExit $duplicate "Duplicate launch $attempt" 1
        Write-PageEvidence $browser $window
        if ($Primary) {
            $Primary.Refresh()
            if ($Primary.HasExited -or !$Primary.MainWindowHandle -or !$Primary.Responding -or
                $Primary.Id -eq $browser.Id -or $Primary.MainWindowHandle -eq $window) {
                throw 'Two separate responsive windows were not found.'
            }
            if (-not $browser.Responding) { throw 'The second client stopped responding.' }
            Write-Host "Pass $attempt confirmed two distinct responsive windows at the same time."
        }
        $browser.Refresh()
        if ($launch.Process.HasExited -or $browser.HasExited -or $browser.MainWindowHandle -ne $window) {
            throw 'The original browser window or its waiting launcher did not survive the duplicate check.'
        }
        # Close only the observed test window through its normal window-close message.
        if (-not $browser.CloseMainWindow()) {
            throw 'The isolated browser window could not be closed.'
        }
        if (-not $browser.WaitForExit(15000)) {
            throw 'The isolated browser stayed running after its window was closed.'
        }
        if ($browser.ExitCode -ne 0) {
            throw "The isolated browser returned exit code $($browser.ExitCode) after window close."
        }
        Assert-LauncherExit $launch "Launch $attempt"
        if ([IO.File]::ReadAllText($marker) -cne $originalMarker -or
            [IO.File]::GetLastWriteTimeUtc($marker) -ne $originalWriteTime -or
            -not [IO.Directory]::Exists($data)) {
            throw 'The second-client browser marker or profile did not survive the window close.'
        }
        Write-Host "Launch ${attempt}: matched Discord URL and isolated profile, opened a window, refused a duplicate, and closed cleanly."
    }
} finally {
    # These handles came from launches in this test or their directly observed browser children.
    for ($index = $ownedProcesses.Count - 1; $index -ge 0; $index--) {
        $process = $ownedProcesses[$index]
        try {
            if (-not $process.HasExited) {
                $process.Kill($true)
                if (-not $process.WaitForExit(5000)) {
                    Write-Warning 'A test process did not exit before its cleanup deadline.'
                }
            }
        } catch {
            Write-Warning 'A test process could not be cleaned up.'
        } finally {
            $process.Dispose()
        }
    }
    # The runner discards the isolated profile. The test never opens or removes browser data files.
}
