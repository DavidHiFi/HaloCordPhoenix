#Requires -Version 7.0
# This test only operates on a fresh, signed-out Windows runner.
param([Parameter(Mandatory)][string]$Exe,[Diagnostics.Process]$Primary)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use a disposable hosted Windows machine.' }
$local=$env:LOCALAPPDATA
$first="$local\DiscordPhoenix"
$base="$local\HaloCordProfiles\Native"
$next="$base\Local\DiscordPhoenix"
$firstPath="$first\app\DiscordDevelopment.exe"
$nextPath="$next\client\DiscordDevelopment.exe"
$firstLauncher="$local\HaloCordPhoenix\HaloCordPhoenix.exe"
$identity="$next\halocord\userplugins\second-profile.txt"
if (Test-Path -LiteralPath $base) { throw 'Second profile already existed.' }
function Find-Native([string]$Image) {
    Get-Process DiscordDevelopment -ErrorAction Ignore | Where-Object {
        $_.Path -eq $Image -and $_.MainWindowHandle -ne [IntPtr]::Zero -and $_.Responding -and
        ($_.Modules.ModuleName -contains 'phoenix.dll')
    }
}
function Assert-Native([Diagnostics.Process]$Client,[string]$Image,[string]$Loader) {
    $Client.Refresh()
    if ($Client.HasExited -or $Client.MainWindowHandle -eq [IntPtr]::Zero -or !$Client.Responding -or $Client.Path -ne $Image) {
        throw 'Expected a responsive native Phoenix window at the selected path.'
    }
    if (!($Client.Modules | Where-Object FileName -eq $Loader)) {throw "Missing HaloCord runtime at $Loader"}
}
function Invoke-Companion([bool]$Prepare,[int]$Expected) {
    $params=@{FilePath=$Exe;WindowStyle='Hidden';PassThru=$true}
    if ($Prepare) {$params.ArgumentList='--prepare'}
    $task=Start-Process @params
    if (!$task.WaitForExit(115000)) {$task.Kill();throw 'Companion timed out.'}
    if ($task.ExitCode -ne $Expected) {throw "Launcher returned $($task.ExitCode), expected $Expected"}
}
function Get-LoginEntry {
    $values=Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction Ignore
    if ($values) {
        $values.PSObject.Properties | Where-Object Name -match 'Discord|HaloCord|Sunbird' |
            Sort-Object Name | ForEach-Object {"$($_.Name)=$($_.Value)"}
    }
}
function Wait-Native([string]$Image,[string]$Root) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep 2
        $active=@(Find-Native $Image)
        if ($active.Count -gt 1) {throw 'Duplicate client detected.'}
        if ($active.Count -eq 1 -and (Test-Path "$Root\session.json") -and (Test-Path "$Root\device_prefs.json")) {
            return $active[0]
        }
    } until ($timer.Elapsed.TotalSeconds -ge 100)
    throw 'Client did not finish starting.'
}
$startedHere=$null -eq $Primary
try {
    if ($startedHere) {
        if (Get-Process DiscordDevelopment -ErrorAction Ignore) { throw 'Requires a clean test desktop.' }
        Start-Process $firstLauncher -WindowStyle Hidden
        $Primary=Wait-Native $firstPath $first
    }
    if (!$Primary){throw 'No primary native window.'}
    $baseline=(Get-LoginEntry) -join '|'
    $main=$Primary.MainWindowHandle
    $dll="$local\HaloCordPhoenix\phoenix.dll"
    Assert-Native $Primary $firstPath $dll
    $probe="$first\halocord\userplugins\first-profile.txt"
    [void][IO.Directory]::CreateDirectory((Split-Path $probe))
    [IO.File]::WriteAllText($probe,'first')
    foreach ($attempt in 1..2) {
        Invoke-Companion $true 0
        if ($attempt -eq 1 -and ((Test-Path "$next\session.json") -or (Test-Path "$next\accounts.json"))) {
            throw 'Preparation copied account data.'
        }
        if (Test-Path "$next\halocord\userplugins\first-profile.txt"){throw 'Settings leaked into secondary.'}
        $timer=[Diagnostics.Stopwatch]::StartNew()
        Invoke-Companion $false 0
        $null=Wait-Native $nextPath $next
        Start-Sleep 6
        foreach ($native in (Get-Process DiscordDevelopment | Where-Object Path -eq $nextPath)) {
            "Peer process $($native.Id) handle $($native.MainWindowHandle) runtime $($native.Modules.ModuleName -contains 'phoenix.dll') working bytes $($native.WorkingSet64)"
        }
        $clients=@(Find-Native $nextPath)
        if ($clients.Count -ne 1) {throw "Expected one second client, found $($clients.Count)."}
        $peer=$clients[0]
        $other=$peer.MainWindowHandle
        if ($Primary.Id -eq $peer.Id -or $main -eq $other) {throw 'Same client'}
        "Launch $attempt reached a native window after $($timer.ElapsedMilliseconds) ms."
        Invoke-Companion $false 1
        Start-Sleep 8
        Assert-Native $Primary $firstPath $dll
        Assert-Native $peer $nextPath "$base\Local\HaloCordPhoenix\phoenix.dll"
        if ((Get-FileHash $firstPath).Hash -ne (Get-FileHash $nextPath).Hash) {throw 'Phoenix builds differ'}
        $peers=@(Find-Native $nextPath)
        "Check primary $main -> $($Primary.MainWindowHandle) secondary $other -> $($peer.MainWindowHandle), native peers $($peers.Count)"
        if ($peer.MainWindowHandle -ne $other -or $Primary.MainWindowHandle -ne $main -or $peers.Count -ne 1) {throw 'A duplicate changed the active pair.'}
        if (((Get-LoginEntry) -join '|') -ne $baseline) {throw 'Second client changed a Windows startup entry.'}
        foreach ($root in $first,$next) {
            foreach ($f in 'session.json','device_prefs.json','halocord\plugins') {
                if (!(Test-Path -LiteralPath "$root\$f")){throw "Missing $f in $root"}
            }
        }
        if ($attempt -eq 1) {
            [void][IO.Directory]::CreateDirectory((Split-Path $identity))
            [IO.File]::WriteAllText($identity,'second')
        }
        if ([IO.File]::ReadAllText($identity) -ne 'second' -or [IO.File]::ReadAllText($probe) -ne 'first' -or
            (Test-Path "$first\halocord\userplugins\second-profile.txt")){throw 'Profile separation failed.'}
        "Pass $attempt confirmed two distinct responsive native windows with independent HaloCord modules and settings. Duplicate refused."
        if (!$peer.CloseMainWindow()) {throw 'Second client refused the close request.'}
        if (!$peer.WaitForExit(6000)) {
            $after=Get-Process -Id $peer.Id -ErrorAction Stop
            "After Close: handle $($after.MainWindowHandle) responsive $($after.Responding)"
            Invoke-Companion $true 1
            if ($after.MainWindowHandle -eq [IntPtr]::Zero) {
                Invoke-Companion $false 0
                $shown=Wait-Native $nextPath $next
                if ($shown.Id -ne $peer.Id) {throw 'Tray reopen changed secondary process.'}
                'Reopened the same tray window.'
            } else {
                Assert-Native $after $nextPath "$base\Local\HaloCordPhoenix\phoenix.dll"
                'Close kept Phoenix running with a window. Native profile still locked.'
            }
            # Simulate a lost peer on this disposable machine only. This tests
            # persistence through a full relaunch separately from closing to tray.
            'Testing recovery after stopping only the disposable peer.'
            Get-Process DiscordDevelopment -ErrorAction Ignore | Where-Object Path -eq $nextPath | Stop-Process -Force -ErrorAction Ignore
            if (!$peer.WaitForExit(10000)) {throw 'Disposable client did not exit.'}
        } elseif ($peer.ExitCode) {
            throw "Second window exited with $($peer.ExitCode)"
        } else {
            'Second client exited cleanly.'
        }
        $timer.Restart()
        while ((Get-Process DiscordDevelopment -ErrorAction Ignore | Where-Object Path -eq $nextPath) -and $timer.Elapsed.TotalSeconds -lt 15) {Start-Sleep 1}
        Assert-Native $Primary $firstPath $dll
        if ($Primary.MainWindowHandle -ne $main){throw 'Primary was replaced'}
    }
    'Native reopen passed with the first window unchanged.'
} finally {
    # This process tree belongs only to this disposable test.
    foreach ($path in @($nextPath, $(if ($startedHere){$firstPath}))) {
        if ($path) {Get-Process DiscordDevelopment -ErrorAction Ignore|Where-Object Path -eq $path | Stop-Process -Force -ErrorAction Ignore}
    }
}
