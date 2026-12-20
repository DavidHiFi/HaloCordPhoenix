#Requires -Version 5.1
param([switch]$HcPaintCaptureWorker)

function Test-HcPaintRunner {
    return $env:RUNNER_ENVIRONMENT -eq 'github-hosted' -and
        $env:GITHUB_ACTIONS -eq 'true' -and
        [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
}

function Test-HcPaintSelection {
    param(
        [Diagnostics.Process]$Client, [IntPtr]$Window, [string]$Image, [string]$Loader,
        [long]$StartedTicks, [long]$FixtureTicks, [int]$RunnerSession
    )

    try {
        $Client.Refresh()
        if ($Window -eq [IntPtr]::Zero -or $Client.HasExited -or $Client.SessionId -ne $RunnerSession -or
            $StartedTicks -lt $FixtureTicks -or $Client.StartTime.ToUniversalTime().Ticks -ne $StartedTicks -or
            $Client.MainWindowHandle -ne $Window -or $Client.MainModule.FileName -ine $Image) {
            return $false
        }
        foreach ($module in $Client.Modules) {
            if ($module.FileName -ieq $Loader) { return $true }
        }
    } catch {
        # An inaccessible or replaced process cannot be selected.
    }
    return $false
}

function Get-HcPaintFrameKind {
    param([Parameter(Mandatory)]$Stats)

    if ($Stats.State -ne 'Read') { return $Stats.State }
    if ($Stats.Untouched -ge 80) { return 'CaptureUnavailable' }
    if ($Stats.Contrast -le 5) { return 'Blank' }
    if ($Stats.Contrast -ge 105 -and $Stats.OutsideCenter -ge 65 -and
        $Stats.ActiveTiles -ge 4 -and $Stats.OuterTiles -ge 2) {
        return 'Structured'
    }
    if ($Stats.Contrast -ge 9 -and $Stats.Contrast -le 256 -and $Stats.ActiveTiles -le 6 -and
        $Stats.OutsideCenter -le [Math]::Floor($Stats.Contrast * 0.02)) {
        return 'CentralSparse'
    }
    return 'Unclassified'
}

function Get-HcPaintOutcome {
    param(
        [ValidateCount(5, 5)][string[]]$Frames,
        [long]$SpanMilliseconds
    )

    if ('TargetChanged' -in $Frames) { return 'TargetChanged' }
    if ($Frames[3] -eq 'Structured' -and $Frames[4] -eq 'Structured') { return 'PaintObserved' }
    if ($SpanMilliseconds -ge 12000) {
        if (@($Frames | Where-Object { $_ -eq 'Blank' }).Count -eq 5) { return 'BlankSuspected' }
        if (@($Frames | Where-Object { $_ -eq 'CentralSparse' }).Count -eq 5) { return 'LoadingSuspected' }
    }
    if ('CaptureUnavailable' -in $Frames) { return 'CaptureUnavailable' }
    if ('WindowUnavailable' -in $Frames) { return 'WindowUnavailable' }
    return 'Unclassified'
}

function Get-HcPaintWorkerOutcome {
    param([int]$Code)

    switch ($Code) {
        0 { 'PaintObserved' }
        20 { 'BlankSuspected' }
        21 { 'LoadingSuspected' }
        22 { 'CaptureUnavailable' }
        23 { 'WindowUnavailable' }
        24 { 'Unclassified' }
        25 { 'TargetChanged' }
        default { 'WorkerUnavailable' }
    }
}

function Invoke-HcPaintProbe {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][ValidateSet('first-open', 'reopen')][string]$Stage,
        [Parameter(Mandatory)][ValidateCount(2, 3)][Diagnostics.Process[]]$Clients,
        [Parameter(Mandatory)][ValidateCount(2, 3)][IntPtr[]]$Windows,
        [Parameter(Mandatory)][ValidateCount(2, 3)][string[]]$Images,
        [Parameter(Mandatory)][ValidateCount(2, 3)][string[]]$Loaders,
        [Parameter(Mandatory)][DateTime]$FixtureStartedUtc,
        [switch]$FreshSignedOut
    )

    if (!$FreshSignedOut -or !(Test-HcPaintRunner)) {
        throw 'The paint probe requires an explicitly selected fresh signed-out fixture on hosted Windows CI.'
    }
    $count = $Clients.Count
    if ($count -ne $Windows.Count -or $count -ne $Images.Count -or $count -ne $Loaders.Count -or
        @($Clients.Id | Sort-Object -Unique).Count -ne $count -or
        @($Windows | Sort-Object -Unique).Count -ne $count) {
        throw 'Supply matching arrays of distinct test processes and windows.'
    }
    if ($FixtureStartedUtc.Kind -ne [DateTimeKind]::Utc -or $FixtureStartedUtc -gt [DateTime]::UtcNow) {
        throw 'Record the fixture start in UTC before starting any clients.'
    }

    $runnerSession = (Get-Process -Id $PID).SessionId
    $started = @()
    for ($i = 0; $i -lt $count; $i++) {
        try {
            $started += $Clients[$i].StartTime.ToUniversalTime().Ticks
        } catch {
            throw 'The selected test process is unavailable.'
        }
        if (!(Test-HcPaintSelection $Clients[$i] $Windows[$i] $Images[$i] $Loaders[$i] $started[$i] $FixtureStartedUtc.Ticks $runnerSession)) {
            throw 'A selected window failed the fresh fixture identity check.'
        }
    }

    $workers = [Diagnostics.Process[]]::new($count)
    $roles = 'main', 'peer-2', 'peer-3'
    # PrintWindow can block. Separate workers share one budget so a stalled window
    # cannot consume another target's sampling time.
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try {
        for ($i = 0; $i -lt $count; $i++) {
            try {
                $launch = New-Object Diagnostics.ProcessStartInfo
                $launch.FileName = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
                $launch.Arguments = '-NoLogo -NoProfile -NonInteractive -File "' +
                    (Join-Path $PSScriptRoot 'paint-probe.ps1') + '" -HcPaintCaptureWorker'
                $launch.UseShellExecute = $false
                $launch.CreateNoWindow = $true
                $launch.RedirectStandardOutput = $true
                $launch.RedirectStandardError = $true
                $inv = [Globalization.CultureInfo]::InvariantCulture
                $launch.EnvironmentVariables['HC_PAINT_FRESH_SIGNED_OUT'] = 'true'
                $launch.EnvironmentVariables['HC_PAINT_FIXTURE_UTC'] = $FixtureStartedUtc.Ticks.ToString($inv)
                $launch.EnvironmentVariables['HC_PAINT_PROCESS_UTC'] = $started[$i].ToString($inv)
                $launch.EnvironmentVariables['HC_PAINT_CLIENT'] = $Clients[$i].Id.ToString($inv)
                $launch.EnvironmentVariables['HC_PAINT_HWND'] = $Windows[$i].ToInt64().ToString($inv)
                $launch.EnvironmentVariables['HC_PAINT_IMAGE'] = $Images[$i]
                $launch.EnvironmentVariables['HC_PAINT_LOADER'] = $Loaders[$i]
                $workers[$i] = [Diagnostics.Process]::Start($launch)
            } catch {
                # Report a category without child output or paths.
            }
        }
        for ($i = 0; $i -lt $count; $i++) {
            $worker = $workers[$i]
            $check = 'WorkerUnavailable'
            if ($null -ne $worker) {
                $remaining = [int][Math]::Max(0, (24000 - $timer.ElapsedMilliseconds))
                $check = if ($worker.WaitForExit($remaining)) {
                    Get-HcPaintWorkerOutcome $worker.ExitCode
                } else {
                    'TimedOut'
                }
            }
            [pscustomobject][ordered]@{ Stage = $Stage; Role = $roles[$i]; PaintCheck = $check }
        }
    } finally {
        $cleanupFailed = $false
        foreach ($worker in $workers) {
            if ($null -eq $worker) { continue }
            try {
                if (!$worker.HasExited) { $worker.Kill() }
                if (!$worker.WaitForExit(1000)) { $cleanupFailed = $true }
            } catch {
                if (!$worker.HasExited) { $cleanupFailed = $true }
            } finally {
                $worker.Dispose()
            }
        }
        if ($cleanupFailed) { throw 'Could not stop a bounded paint worker.' }
    }
}

function Invoke-HcPaintCaptureWorker {
    $ErrorActionPreference = 'Stop'
    $client = $null
    try {
        if ($env:HC_PAINT_FRESH_SIGNED_OUT -ne 'true' -or !(Test-HcPaintRunner)) { return 26 }
        $fixtureTicks = [long]$env:HC_PAINT_FIXTURE_UTC
        $startedTicks = [long]$env:HC_PAINT_PROCESS_UTC
        if ($fixtureTicks -le 0 -or $fixtureTicks -gt [DateTime]::UtcNow.Ticks) { return 26 }
        $window = [IntPtr]([long]$env:HC_PAINT_HWND)
        $client = [Diagnostics.Process]::GetProcessById([int]$env:HC_PAINT_CLIENT)
        $session = (Get-Process -Id $PID).SessionId
        $selection = @{
            Client = $client; Window = $window; Image = $env:HC_PAINT_IMAGE; Loader = $env:HC_PAINT_LOADER
            StartedTicks = $startedTicks; FixtureTicks = $fixtureTicks; RunnerSession = $session
        }
        if (!(Test-HcPaintSelection @selection)) { return 25 }
        Add-Type -Path (Join-Path $PSScriptRoot 'PaintPixels.cs')
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $frames = @()
        foreach ($round in 1..5) {
            if (!(Test-HcPaintSelection @selection)) { return 25 }
            $mark = $timer.ElapsedMilliseconds
            if ($round -eq 1) { $firstMark = $mark }
            $stats = [HaloCord.Smoke.PaintPixels]::Capture($window, $client.Id)
            if (!(Test-HcPaintSelection @selection) -or $stats.State -eq 'TargetChanged') { return 25 }
            $frames += Get-HcPaintFrameKind $stats
            if ($round -lt 5) { Start-Sleep -Milliseconds 3100 }
        }
        switch (Get-HcPaintOutcome $frames ($mark - $firstMark)) {
            'PaintObserved' { return 0 }
            'BlankSuspected' { return 20 }
            'LoadingSuspected' { return 21 }
            'CaptureUnavailable' { return 22 }
            'WindowUnavailable' { return 23 }
            'TargetChanged' { return 25 }
            default { return 24 }
        }
    } catch {
        return 26
    } finally {
        if ($null -ne $client) { $client.Dispose() }
    }
}

if ($HcPaintCaptureWorker) { exit (Invoke-HcPaintCaptureWorker) }
