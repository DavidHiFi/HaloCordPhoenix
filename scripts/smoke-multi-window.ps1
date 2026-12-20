#Requires -Version 7.0
# This test only operates on a fresh, signed-out Windows runner.
param([Parameter(Mandatory)][string]$Exe,[Diagnostics.Process]$Primary,
      [Parameter(Mandatory)][datetime]$FixtureStartedUtc)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use a disposable hosted Windows machine.' }
. "$PSScriptRoot/window-probe.ps1"
. "$PSScriptRoot/paint-probe.ps1"
$local=$env:LOCALAPPDATA
$first="$local\DiscordPhoenix"
$base="$local\HaloCordProfiles\Native"
if ($FixtureStartedUtc.Kind -ne 'Utc' -or $FixtureStartedUtc -gt [datetime]::UtcNow -or
    $FixtureStartedUtc -lt [datetime]::UtcNow.AddHours(-1)) {
    throw 'Expected a recent UTC timestamp from before installation.'
}
foreach ($root in $first,"$local\HaloCordPhoenix") {
    $dir=Get-Item -LiteralPath $root -ErrorAction Stop
    if (!$dir.PSIsContainer -or $dir.CreationTimeUtc -lt $FixtureStartedUtc -or
        ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Use a clean primary profile and install created during this test.'
    }
}
$next="$base\Local\DiscordPhoenix"
function Get-NativeImageName([string]$App) {
    $allowed='Discord.exe','DiscordDevelopment.exe','DiscordCanary.exe','DiscordPTB.exe'
    $manifest=Join-Path $App 'discord-packaging.json'
    if (Test-Path -LiteralPath $manifest -PathType Leaf) {
        $package=Get-Content -LiteralPath $manifest -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
        if ($package.ContainsKey('runtime_executable')) {
            $image=$package.runtime_executable
            if ($image -isnot [string] -or $image -notin $allowed -or
                !(Test-Path -LiteralPath (Join-Path $App $image) -PathType Leaf)) {
                throw 'Invalid or missing Phoenix runtime in discord-packaging.json.'
            }
            return $image
        }
    }
    $images=@($allowed | Where-Object {Test-Path -LiteralPath (Join-Path $App $_) -PathType Leaf})
    if ($images.Count -ne 1) {throw 'Expected one unambiguous Phoenix executable.'}
    return $images[0]
}
$exeName=Get-NativeImageName "$first\app"
$clientName=[IO.Path]::GetFileNameWithoutExtension($exeName)
$firstPath="$first\app\$exeName"
$pin = Get-Content -LiteralPath "$PSScriptRoot/../package/candidate-pin.json" -Raw -Encoding utf8 | ConvertFrom-Json
$expectedVersion = Get-HcStablePin $pin
Assert-HcStableImage $firstPath $expectedVersion
$nextPath="$next\client\$exeName"
$thirdBase="$local\HaloCordProfiles\Native-3"
$third="$thirdBase\Local\DiscordPhoenix"
$thirdPath="$third\client\$exeName"
$firstLauncher="$local\HaloCordPhoenix\HaloCordPhoenix.exe"
$identity="$next\halocord\userplugins\second-profile.txt"
if (Test-Path -LiteralPath $base) { throw 'Second profile already existed.' }
if (Test-Path -LiteralPath $thirdBase) { throw 'Third profile already existed.' }
function Find-Native([string]$Image) {
    Get-Process -Name $clientName -ErrorAction Ignore | Where-Object {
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
    if ($Loader -ne $dll -and (Get-FileHash -LiteralPath $Loader).Hash -ne $mainLoaderHash) {
        throw 'A peer has a different HaloCord runtime.'
    }
}
function Assert-Appearance([string]$Root) {
    $peerHome=Join-Path $Root 'halocord'
    $config=Get-Content -LiteralPath "$peerHome\plugins.json" -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
    if ('fleet-disabled' -notin $config.disabled -or 'fleet-disabled' -in $config.enabled) {throw 'A disabled plugin became active.'}
    if ($config.settings.'hc-panel-layout'.iconSize -ne 22 -or $config.settings.'hc-fake-voice'.muteButton -ne $true) {throw 'Button preferences missing.'}
    if ($config.settings.'hc-fake-voice'.ContainsKey('fakeMute') -or $config.ContainsKey('remote_shell')) {throw 'Private settings leaked into a peer.'}
    if ((Get-Content "$peerHome\account-buttons.conf" -Raw -Encoding utf8) -notmatch '(?m)^inline=$') {throw 'Empty inline preference lost.'}
    if ((Get-FileHash -LiteralPath "$peerHome\themes\fleet-check.theme.css").Hash -ne (Get-FileHash -LiteralPath $style).Hash) {
        throw 'The peer theme is different from the original.'
    }
    foreach ($pkg in $packages) {
        if ((Get-FileHash $pkg.FullName).Hash -ne (Get-FileHash "$peerHome\plugins\$($pkg.Name)").Hash) {
            throw 'Installed plugin differs from the main profile.'
        }
    }
}
function Assert-ImportedPanel([string]$File) {
    $after=Get-Content -LiteralPath $File -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
    $panel=$after.settings.'hc-panel-layout'
    if ($panel.iconSize -ne 24 -or $panel.userPanelLayout -ne 'split_grid3' -or
        $panel.buttonActiveColors -ne 'hc-fake-voice.mute=#abc' -or
        $panel.buttonOrder -ne 'hc-fake-voice.deafen, hc-fake-voice.mute' -or
        $panel.hiddenButtons -ne 'hc-fake-voice.deafen') {
        throw 'Imported panel did not survive the next launch.'
    }
    if ($after.settings.'hc-fake-voice'.fakeMute -ne $false -or
        $after.settings.'hc-fake-voice'.muteButton -ne $true -or $panel.Contains('enabled') -or
        $after.Contains('quickCss') -or $after.settings.Contains('Other')) {
        throw 'Panel import changed a private or unrelated preference.'
    }
}
function Invoke-Companion([bool]$Prepare,[int]$Expected,[string[]]$Selection=@()) {
    $params=@{FilePath=$Exe;WindowStyle='Hidden';PassThru=$true}
    if ($Prepare) {$Selection+='--prepare'}
    if ($Selection.Count) {$params.ArgumentList=$Selection}
    $task=Start-Process @params
    if (!$task.WaitForExit(115000)) {$task.Kill();throw 'Companion timed out.'}
    if ($task.ExitCode -ne $Expected) {throw "Launcher returned $($task.ExitCode), expected $Expected"}
}
function Test-SimultaneousOpen {
    # Same target, two different starting profiles. Keep both environments
    # private to their own subprocess, including when the test is interrupted.
    $requests = @()
    try {
        foreach ($fromPeer in $true,$false) {
            $info = [Diagnostics.ProcessStartInfo]::new($Exe)
            $info.UseShellExecute = $false
            $info.CreateNoWindow = $true
            $info.WindowStyle = 'Hidden'
            $info.ArgumentList.Add('--profile')
            $info.ArgumentList.Add('3')
            if ($fromPeer) {
                $info.Environment['HALOCORD_MAIN_APP'] = "$first\app"
                $info.Environment['HALOCORD_SECONDARY'] = '1'
                $info.Environment['LOCALAPPDATA'] = "$base\Local"
                $info.Environment['APPDATA'] = "$base\Roaming"
            }
            $requests += [Diagnostics.Process]::Start($info)
        }
        foreach ($request in $requests) {
            if (!$request.WaitForExit(115000)) { throw 'Concurrent open timed out.' }
        }
        if (($requests.ExitCode | Sort-Object) -join ',' -ne '0,1') {
            throw 'Concurrent opens did not produce exactly one success and one refusal.'
        }
    } finally {
        foreach ($request in $requests) {
            if (!$request.HasExited) {
                $request.Kill()
                [void]$request.WaitForExit(5000)
            }
            $request.Dispose()
        }
    }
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
    $label=if ($Root -eq $first) {'main'} elseif ($Root -eq $next) {'second'} else {'third'}
    Write-Host "Checking the $label native window."
    $previous=$null
    do {
        Start-Sleep 2
        $active=@(Find-Native $Image)
        if ($active.Count -gt 1) {throw 'Duplicate client detected.'}
        # A signed-out client need not write session.json. Require the same
        # responsive window and loaded runtime on consecutive samples instead.
        if ($active.Count -eq 1 -and (Test-Path "$Root\device_prefs.json" -PathType Leaf)) {
            $key="$($active[0].Id)-$($active[0].MainWindowHandle)"
            if ($key -eq $previous) { return $active[0] }
            $previous=$key
        } else { $previous=$null }
    } until ($timer.Elapsed.TotalSeconds -ge 100)
    $processes=@(Get-Process -Name $clientName -ErrorAction Ignore|Where-Object Path -eq $Image)
    foreach ($proc in $processes) {
        Write-Host "$label process $($proc.Id) has window $($proc.MainWindowHandle -ne [IntPtr]::Zero), responsive $($proc.Responding), runtime $($proc.Modules.ModuleName -contains 'phoenix.dll')"
    }
    $session=Test-Path -LiteralPath "$Root\session.json"
    $prefs=Test-Path -LiteralPath "$Root\device_prefs.json"
    throw "The $label client did not finish starting. Processes $($processes.Count), ready $($active.Count), session file $session, device preferences $prefs."
}
$startedHere=$null -eq $Primary
try {
    if ($startedHere) {
        if (Get-Process -Name $clientName -ErrorAction Ignore) { throw 'Requires a clean test desktop.' }
        Start-Process $firstLauncher -WindowStyle Hidden
        $Primary=Wait-Native $firstPath $first
    }
    if (!$Primary){throw 'No primary native window.'}
    $baseline=(Get-LoginEntry) -join '|'
    $main=$Primary.MainWindowHandle
    $dll="$local\HaloCordPhoenix\phoenix.dll"
    $mainLoaderHash=(Get-FileHash -LiteralPath $dll).Hash
    Assert-Native $Primary $firstPath $dll
    $probe="$first\halocord\userplugins\first-profile.txt"
    [void][IO.Directory]::CreateDirectory((Split-Path $probe))
    [IO.File]::WriteAllText($probe,'first')
    # A comment-only disabled fixture makes zero-file comparisons fail.
    $primaryHome="$first\halocord"
    [void][IO.Directory]::CreateDirectory("$primaryHome\plugins")
    $choicesFile="$primaryHome\plugins.json"
    $choices=if(Test-Path -LiteralPath $choicesFile) {
        Get-Content -LiteralPath $choicesFile -Raw -Encoding utf8|ConvertFrom-Json -AsHashtable
    } else {@{}}
    $choices.disabled=@($choices.disabled | Where-Object {$_})+'fleet-disabled'
    if (-not $choices.settings) {$choices.settings=@{}}
    $choices.settings['hc-panel-layout']=@{iconSize=22}
    $choices.settings['hc-fake-voice']=@{muteButton=$true;fakeMute=$false}
    $choices.remote_shell=$false
    [IO.File]::WriteAllText($choicesFile,($choices|ConvertTo-Json -Depth 35))
    [IO.File]::WriteAllText("$primaryHome\account-buttons.conf","above=1" + [char]10 + "inline=" + [char]10)
    [IO.File]::WriteAllText("$primaryHome\plugins\fleet-disabled.js","// @enabled false")
    $disabledFixture="$primaryHome\plugins\fleet-disabled.js"
    $fixtureHash=(Get-FileHash -LiteralPath $disabledFixture -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$disabledFixture.catalogue",(@('v1','fleet-disabled.js','site',$fixtureHash,'') -join [char]10))
    $style="$first\halocord\themes\fleet-check.theme.css"
    [void][IO.Directory]::CreateDirectory((Split-Path $style))
    [IO.File]::WriteAllText($style,'/* profile copy check */')
    $packages=@(Get-ChildItem "$first\halocord\plugins" -File | Where-Object Extension -in @('.wasm','.js'))
    if (!$packages.Count) {throw 'Missing the required plugin fixture.'}
    Invoke-Companion $true 2 @('--profile','1')
    Invoke-Companion $false 2 @('--copy-panel')
    Invoke-Companion $false 2 @('--copy-missing')
    Invoke-Companion $false 2 @('--profile','2','--copy-panel','--copy-missing')
    Invoke-Companion $true 2 @('--copy-missing','--profile','2')
    Invoke-Companion $false 2 @('--new','--copy-missing')
    Invoke-Companion $false 1 @('--copy-missing','--profile','2')
    Invoke-Companion $false 2 @('--new','--copy-panel')
    Invoke-Companion $true 2 @('--copy-panel','--profile','2')
    Invoke-Companion $false 1 @('--copy-panel','--profile','2')
    Invoke-Companion $true 2 @('--profile','..\Main')
    $export=Join-Path $env:RUNNER_TEMP 'TestCord panel export.json'
    $exportArg='"' + $export + '"'
    $sample=@{
        settings=@{plugins=@{
            PanelLayout=@{
                enabled=$true
                userPanelLayout='split_grid3'
                iconSize=24
                buttonConfigs=@{
                    'Fake Mute'=@{order=2;colorfulActiveButton=$true;color='#abc'}
                    'Fake Deafen'=@{order=1;hidden=$true}
                }
            }
            Other=@{iconSize=18}
        }}
        quickCss='ignored'
    }
    Set-Content -LiteralPath $export -Encoding utf8BOM -Value ($sample|ConvertTo-Json -Depth 10)
    Invoke-Companion $false 2 @('--import-panel',$exportArg)
    Invoke-Companion $false 2 @('--profile','2','--apply')
    Invoke-Companion $false 2 @('--new','--import-panel',$exportArg)
    Invoke-Companion $false 1 @('--profile','1','--import-panel',$exportArg,'--apply')
    foreach ($attempt in 1..2) {
        Invoke-Companion $true 0
        if ($attempt -eq 1 -and ((Test-Path "$next\session.json") -or (Test-Path "$next\accounts.json"))) {
            throw 'Preparation copied account data.'
        }
        if (Test-Path "$next\halocord\userplugins\first-profile.txt"){throw 'Settings leaked into secondary.'}
        if ($attempt -eq 1) {
            Assert-Appearance $next
            $copyTarget="$next\halocord\plugins.json"
            $custom=Get-Content -LiteralPath $copyTarget -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
            $custom.settings.'hc-panel-layout'.iconSize=18
            $custom.settings.'hc-fake-voice'.fakeMute=$false
            [IO.File]::WriteAllText($copyTarget,($custom|ConvertTo-Json -Depth 35))
            $expectedBackup=(Get-FileHash $copyTarget).Hash
            Invoke-Companion $false 0 @('--copy-panel','--profile','2')
            $applied=Get-Content -LiteralPath $copyTarget -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
            if ($applied.settings.'hc-panel-layout'.iconSize -ne 22 -or
                $applied.settings.'hc-fake-voice'.fakeMute -ne $false -or
                (Get-FileHash "$copyTarget.bak-before-panel-copy").Hash -ne $expectedBackup) {throw 'Panel copy failed to preserve local preferences or rollback.'}
            $beforeImport=(Get-FileHash $copyTarget).Hash
            Invoke-Companion $false 0 @('--profile','2','--import-panel',$exportArg)
            if ((Get-FileHash $copyTarget).Hash -ne $beforeImport) {throw 'Preview changed the target.'}
            Invoke-Companion $false 0 @('--profile','2','--import-panel',$exportArg,'--apply')
            Assert-ImportedPanel $copyTarget
            if ((Get-FileHash "$copyTarget.bak-before-panel-copy").Hash -ne $expectedBackup) {throw 'Import replaced the original rollback file.'}
            # Add one managed plugin after setup and check that a private
            # plugin and an edited local theme stay out of the copy.
            $catalog='https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json'
            $repos="$primaryHome\repos.json"
            $bindings="$primaryHome\plugin-sources.json"
            $registered=if(Test-Path -LiteralPath $repos) {@(Get-Content -LiteralPath $repos -Raw -Encoding utf8 | ConvertFrom-Json)}
            $sources=if(Test-Path -LiteralPath $bindings) {Get-Content -LiteralPath $bindings -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable} else {@{}}
            $sources['fleet-late']=$catalog
            [IO.File]::WriteAllText($bindings,($sources|ConvertTo-Json -Depth 8))
            [IO.File]::WriteAllText($repos,(ConvertTo-Json -InputObject @(@($registered)+$catalog | Where-Object {$_} | Select-Object -Unique)))
            [IO.File]::WriteAllText("$primaryHome\plugins\fleet-late.js","// @enabled false")
            $fixture = "$primaryHome\plugins\fleet-late.js"
            $digest = (Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash.ToLowerInvariant()
            [IO.File]::WriteAllText("$fixture.catalogue",(@('v1','fleet-late.js',$catalog,$digest,'') -join [char]10))
            [IO.File]::WriteAllText("$primaryHome\plugins\fleet-private.js","// @enabled false")
            [IO.File]::WriteAllText("$primaryHome\themes\fleet-private.theme.css","/* private */")
            $late="$next\halocord\plugins\fleet-late.js"
            $beforeLate = Get-Content -LiteralPath $copyTarget -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
            if ('fleet-late' -in $beforeLate.disabled -or 'fleet-late' -in $beforeLate.enabled) {throw 'Late plugin fixture has a pre-existing override.'}
            Invoke-Companion $false 0 @('--profile','2','--copy-missing')
            if ((Get-FileHash "$primaryHome\plugins\fleet-late.js").Hash -ne (Get-FileHash $late).Hash -or
                (Test-Path "$next\halocord\plugins\fleet-private.js") -or
                (Test-Path "$next\halocord\themes\fleet-private.theme.css")) {throw 'Copy included unmanaged files or missed the new catalog package.'}
            $afterCopy=Get-Content -LiteralPath $copyTarget -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
            # The catalogue package carries its own default. No override should be
            # manufactured for either this release or future versions.
            if ('fleet-late' -in $afterCopy.disabled -or 'fleet-late' -in $afterCopy.enabled -or
                (Get-Content -LiteralPath $late -Raw -Encoding utf8).Trim() -ne '// @enabled false') {throw 'Copy changed the default or added a plugin override.'}
            $copyHash=(Get-FileHash $copyTarget).Hash
            [IO.File]::WriteAllText($late,"// @enabled false"+[char]10+"// private edit")
            $modifiedHash=(Get-FileHash $late).Hash
            Invoke-Companion $false 0 @('--profile','2','--copy-missing')
            if ((Get-FileHash $late).Hash -ne $modifiedHash -or (Get-FileHash $copyTarget).Hash -ne $copyHash) {throw 'Second package copy replaced private edits.'}
            'Late catalog package, preserved default, local changes and repeat copy passed.'
        }
        elseif ((Get-FileHash "$next\halocord\plugins\fleet-disabled.js").Hash -ne (Get-FileHash "$primaryHome\plugins\fleet-disabled.js").Hash) {throw 'Plugin lost on reopen.'}
        Assert-ImportedPanel $copyTarget
        $timer=[Diagnostics.Stopwatch]::StartNew()
        Invoke-Companion $false 0
        $null=Wait-Native $nextPath $next
        Start-Sleep 6
        foreach ($native in (Get-Process -Name $clientName | Where-Object Path -eq $nextPath)) {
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
        Invoke-Companion $false 1 @('--profile','2','--import-panel',$exportArg,'--apply')
        Assert-ImportedPanel $copyTarget
        "Panel preview, import, active profile lock and layout passed on launch $attempt."
        if ((Get-FileHash $firstPath).Hash -ne (Get-FileHash $nextPath).Hash) {throw 'Phoenix builds differ'}
        $peers=@(Find-Native $nextPath)
        "Check primary $main -> $($Primary.MainWindowHandle) secondary $other -> $($peer.MainWindowHandle), native peers $($peers.Count)"
        if ($peer.MainWindowHandle -ne $other -or $Primary.MainWindowHandle -ne $main -or $peers.Count -ne 1) {throw 'A duplicate changed the active pair.'}
        if (((Get-LoginEntry) -join '|') -ne $baseline) {throw 'Second client changed a Windows startup entry.'}
        foreach ($root in $first,$next) {
            foreach ($f in 'device_prefs.json','halocord\plugins') {
                if (!(Test-Path -LiteralPath "$root\$f")){throw "Missing $f in $root"}
            }
        }
        if ($attempt -eq 1) {
            [void][IO.Directory]::CreateDirectory((Split-Path $identity))
            [IO.File]::WriteAllText($identity,'second')
            Invoke-Companion $true 0 @('--new')
            if ((Test-Path "$third\session.json") -or (Test-Path "$third\accounts.json") -or
                (Test-Path "$third\halocord\userplugins\first-profile.txt") -or
                (Test-Path "$third\halocord\userplugins\second-profile.txt")) {throw 'Third client copied personal state.'}
            Assert-Appearance $third
            Test-SimultaneousOpen
            $thirdClient=Wait-Native $thirdPath $third
            $thirdHandle=$thirdClient.MainWindowHandle
            Assert-Native $thirdClient $thirdPath "$thirdBase\Local\HaloCordPhoenix\phoenix.dll"
            if ((Get-FileHash $thirdPath).Hash -ne (Get-FileHash $firstPath).Hash) {throw 'Third window has a different Phoenix build.'}
            if (@($main,$other,$thirdHandle | Sort-Object -Unique).Count -ne 3) {throw 'Expected three independent native windows.'}
            Invoke-Companion $true 1 @('--profile','3')
            Invoke-Companion $false 1 @('--copy-panel','--profile','3')
            Invoke-Companion $false 1 @('--copy-missing','--profile','3')
            Invoke-Companion $true 1 @('--profile','2')
            Assert-Native $peer $nextPath "$base\Local\HaloCordPhoenix\phoenix.dll"
            Assert-Native $Primary $firstPath $dll
            "Three native windows detected. Compared $($packages.Count) packages and an independent theme. Sign-in and paint checks follow."
        }
        Assert-Native $thirdClient $thirdPath "$thirdBase\Local\HaloCordPhoenix\phoenix.dll"
        if ($thirdHandle -ne $thirdClient.MainWindowHandle) {throw 'Reopening the second profile replaced the third.'}
        $windowProbe = @{
            Stage = $(if ($attempt -eq 1) { 'first-open' } else { 'reopen' })
            Clients = @($Primary, $peer, $thirdClient)
            Images = @($firstPath, $nextPath, $thirdPath)
            Loaders = @($dll, "$base\Local\HaloCordPhoenix\phoenix.dll", "$thirdBase\Local\HaloCordPhoenix\phoenix.dll")
        }
        $observations = @(Invoke-HcWindowProbe @windowProbe)
        foreach ($sample in $observations) {
            Write-Host ($sample | ConvertTo-Json -Compress)
            if ($sample.Notice -match 'Expir|Update') {
                Write-Warning "$($sample.Role) reported $($sample.Notice) on $($sample.Stage)."
            }
        }
        if ($observations.Count -ne 3) { throw 'Missing a test profile.' }
        if ($observations.Notice -contains 'Expired') {throw 'Discord reported an expired build in a test client.'}
        if ($observations.WindowCheck -ne 'ObservedHealthy' -or $observations.Notice -ne 'SignedOut') {
            $reasons = @($observations | Where-Object { $_.WindowCheck -ne 'ObservedHealthy' -or $_.Notice -ne 'SignedOut' } |
                ForEach-Object { "$($_.Role) $($_.WindowCheck) ($($_.Notice))" })
            throw ('Sign-in was not clear and responsive. Capture skipped. ' + ($reasons -join ', '))
        }
        $paint = @(Invoke-HcPaintProbe @windowProbe -Windows @($main, $other, $thirdHandle) -FixtureStartedUtc $FixtureStartedUtc -FreshSignedOut)
        foreach ($sample in $paint) {
            Write-Host ($sample | ConvertTo-Json -Compress)
        }
        if ($paint.Count -ne 3 -or $paint.PaintCheck -ne 'PaintObserved') {
            throw 'Could not confirm a painted window for each client.'
        }
        # The splash may advance to an expiry screen while paint is sampled.
        # Recheck the same processes, modules and handles at the end.
        $expectedWindows = @($main, $other, $thirdHandle)
        foreach ($i in 0..2) {
            $client = $windowProbe.Clients[$i]
            $handle = $expectedWindows[$i]
            $notice = Get-HcWindowNotice -Window $handle -ClientId $client.Id
            $sample = Get-HcWindowSample $client $windowProbe.Images[$i] $windowProbe.Loaders[$i]
            Write-Host "After paint, profile $i reported $notice."
            if ($notice -ne 'SignedOut' -or $sample.Identity -ne 'Matched' -or
                $sample.Health -ne 'NotHung' -or $sample.Geometry -ne 'Visible' -or
                $sample.Window -ne $handle) {
                throw 'A profile changed or lost its usable sign-in form during paint sampling.'
            }
        }
        if ([IO.File]::ReadAllText($identity) -ne 'second' -or [IO.File]::ReadAllText($probe) -ne 'first' -or
            (Test-Path "$first\halocord\userplugins\second-profile.txt")){throw 'Profile separation failed.'}
        "Pass $attempt confirmed three distinct responsive signed-out windows with matching HaloCord modules and independent settings. Duplicate refused."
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
            Get-Process -Name $clientName -ErrorAction Ignore | Where-Object Path -eq $nextPath | Stop-Process -Force -ErrorAction Ignore
            if (!$peer.WaitForExit(10000)) {throw 'Disposable client did not exit.'}
        } elseif ($peer.ExitCode) {
            throw "Second window exited with $($peer.ExitCode)"
        } else {
            'Second client exited cleanly.'
        }
        $timer.Restart()
        while ((Get-Process -Name $clientName -ErrorAction Ignore | Where-Object Path -eq $nextPath) -and $timer.Elapsed.TotalSeconds -lt 15) {Start-Sleep 1}
        Assert-Native $Primary $firstPath $dll
        if ($Primary.MainWindowHandle -ne $main){throw 'Primary was replaced'}
    }
    'Native reopen passed with the first window unchanged.'
} finally {
    # This process tree belongs only to this disposable test.
    foreach ($path in @($thirdPath, $nextPath, $(if ($startedHere){$firstPath}))) {
        if ($path) {Get-Process -Name $clientName -ErrorAction Ignore|Where-Object Path -eq $path | Stop-Process -Force -ErrorAction Ignore}
    }
}
