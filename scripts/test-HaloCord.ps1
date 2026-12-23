#Requires -Version 5.1
# Offline test. No real downloads or apps are launched.
$ErrorActionPreference='Stop'
$tool=Join-Path $PSScriptRoot 'HaloCord.ps1'
$prior=$env:LOCALAPPDATA
$testRoot=Join-Path ([IO.Path]::GetTempPath()) ('HaloCord-test-'+[guid]::NewGuid().ToString('N'))
$stable='halocord-111111111111'
$nightly='nightly-222222222222'
$dev='developer-333333333333'
$next='nightly-444444444444'
$assetName='HaloCordPhoenix-Windows-x64.zip'
$fixtures=@{}
$fixtureNetwork=$true
$downloadFailure=$false
function Invoke-RestMethod {
    param($Uri,$TimeoutSec,$UserAgent)
    if (!$fixtureNetwork) { throw 'This command must work offline' }
    if ($Uri -notlike 'https://api.github.com/repos/DavidHiFi/HaloCordPhoenix/releases*') { throw 'Wrong repository' }
    foreach($name in $fixtures.Keys){
        if($Uri.EndsWith('/latest') -and $name -ne $stable){continue}
        if($Uri.Contains('/tags/') -and !$Uri.EndsWith('/'+$name)){continue}
        $package=$fixtures[$name]
        [pscustomobject]@{tag_name=$name;draft=$false;prerelease=($name -ne $stable);published_at=$package.Published
            assets=@([pscustomobject]@{name=$assetName;digest="sha256:$($package.Hash)";size=$package.Bytes})}
    }
}
function Invoke-WebRequest {
    param($Uri,[switch]$UseBasicParsing,$OutFile,$TimeoutSec)
    if (!$fixtureNetwork) { throw 'This command must work offline' }
    $prefix='https://github.com/DavidHiFi/HaloCordPhoenix/releases/download/'
    if (!$Uri.StartsWith($prefix) -or !$Uri.EndsWith("/$assetName")) { throw 'Wrong asset' }
    $name=$Uri.Substring($prefix.Length).Split('/')[0]
    if (!$fixtures.ContainsKey($name)) { throw 'No fixture for this release' }
    if ($downloadFailure) {
        [IO.File]::WriteAllText($OutFile,'partial download')
        throw 'Fixture download interrupted'
    }
    Copy-Item -LiteralPath $fixtures[$name].Path -Destination $OutFile
}
function Start-Process { throw 'No app may launch during the offline test' }

function Expect-Failure([scriptblock]$Test,[string]$Message){
    try{& $Test|Out-Null}catch{if($_.Exception.Message -match $Message){return};throw}
    throw "Expected error matching $Message"
}
function New-Fixture([string]$Name,[switch]$Broken){
    $payload=Join-Path $testRoot $Name
    $archive="$payload.zip"
    [void][IO.Directory]::CreateDirectory($payload)
    $loaderFile='phoenix.dll'
    if ($Broken) { $loaderFile='unexpected.dll' }
    foreach ($file in 'HaloCordPhoenix.exe',$loaderFile,'version.txt') {
        [IO.File]::WriteAllText((Join-Path $payload $file),"$Name $file")
    }
    # Stable stands for a build from before Setup carried the plugins.
    if ($Name -ne $stable) { [IO.File]::WriteAllText("$payload/plugins.pack","$Name plugins") }
    [IO.Compression.ZipFile]::CreateFromDirectory($payload,$archive)
    [pscustomobject]@{Path=$archive;Hash=(Get-FileHash -LiteralPath $archive).Hash.ToLowerInvariant()
        Bytes=(Get-Item -LiteralPath $archive).Length;Published='2026-12-20'}
}
function Assert-Selected([string]$Tag){
    if ("Selected $Tag" -cnotin @(& $tool status) -or
        "Portable build $Tag selected" -cnotin @(& $tool doctor) -or
        [IO.File]::ReadAllText("$builds/$Tag/version.txt") -cne "$Tag version.txt") {
        throw "Wrong portable build selected for $Tag"
    }
}
function Get-PortableSnapshot {
    Get-ChildItem -LiteralPath $builds -Force -Recurse | Sort-Object FullName | ForEach-Object {
        if ($_.PSIsContainer) { $_.FullName }
        else { '{0} {1}' -f $_.FullName,(Get-FileHash -LiteralPath $_.FullName).Hash }
    }
}
function Assert-PortableSnapshot([string[]]$Expected,[string]$Case){
    if (Compare-Object $Expected @(Get-PortableSnapshot)) { throw "Changed portable files or selection after $Case" }
}
try{
    [void][IO.Directory]::CreateDirectory($testRoot)
    $env:LOCALAPPDATA=$testRoot
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    foreach ($name in $stable,$nightly,$dev) { $fixtures[$name]=New-Fixture $name }
    $builds=Join-Path $testRoot 'HaloCordBuilds'
    $empty=(& $tool doctor) -join ' '
    $page = Join-Path $testRoot 'Client health.html'
    $sample = & $tool health -Report $page
    $body = Get-Content -LiteralPath $page -Raw
    if ($sample.Window -ne 'Closed' -or $sample.CPU -ne 'Unavailable' -or
        $body -notmatch 'No separate Phoenix' -or $body.Contains($testRoot) -or $body -match '<script|https?://') {
        throw 'The offline health report misread a clean install or exposed private information'
    }
    foreach ($path in $page,"$page.txt") {
        $rejected = $false
        try { $null = & $tool health -Report $path } catch { $rejected = $true }
        if (!$rejected) { throw 'Health report accepted an existing file or the wrong file type' }
    }
    if ($empty -notmatch 'No separate Phoenix' -or $empty -notmatch 'No portable' -or (Test-Path $builds)) {
        throw 'The read-only report changed or misread a fresh profile'
    }
    $installed=Join-Path $testRoot 'HaloCordPhoenix'
    [void][IO.Directory]::CreateDirectory("$testRoot/Sunbird")
    [IO.File]::WriteAllText("$testRoot/Sunbird/sunbird.exe",'fixture')
    if (((& $tool doctor) -join ' ') -notmatch 'Legacy launcher found') { throw 'Missing legacy installation' }
    [void][IO.Directory]::CreateDirectory("$installed/discord/99.0.0.0")
    [void][IO.Directory]::CreateDirectory($builds)
    [IO.File]::WriteAllText("$installed/version.txt",'do-not-print')
    [IO.File]::WriteAllText("$builds/current.txt",'do-not-print')
    $damaged=(& $tool doctor) -join ' '
    if ($damaged -notmatch 'Use Repair' -or $damaged -notmatch 'update is waiting' -or
        $damaged -notmatch 'incomplete' -or $damaged -match 'do-not-print|HaloCord-test-') { throw 'Unexpected repair report' }
    foreach($file in 'HaloCordPhoenix.exe','phoenix.dll','HaloCordPhoenix-Setup.exe'){
        [IO.File]::WriteAllText("$installed/$file",'fixture')
    }
    if (((& $tool doctor) -join ' ') -notmatch 'version unknown') { throw 'Unexpected version report' }
    foreach($suffix in '-dev.12','-pre.77','') {
        $stamp="2026.12.20.0400-111111111111$suffix"
        [IO.File]::WriteAllText("$installed/version.txt",$stamp)
        if ("HaloCord $stamp" -notin @(& $tool doctor)) {throw 'Missing build number'}
    }
    $listed=@(& $tool list)
    if ($listed.Count -ne 3 -or 'stable' -notin $listed.Channel -or
        'nightly' -notin $listed.Channel -or 'developer' -notin $listed.Channel) { throw 'Not all channels were listed' }
    & $tool install stable
    Assert-Selected $stable
    & $tool install $nightly
    Assert-Selected $nightly
    if ([IO.File]::ReadAllText("$builds/$nightly/plugins.pack") -cne "$nightly plugins") { throw 'The plugins were not installed' }
    & $tool install nightly
    Assert-Selected $nightly
    & $tool install developer
    Assert-Selected $dev
    [IO.File]::WriteAllText("$installed/preferences.txt",'keep profile choice')
    [IO.File]::WriteAllText("$builds/$stable/notes.txt",'keep build notes')
    $fixtureNetwork=$false
    # Starting at Developer, traverse all six directed channel changes.
    foreach ($tag in $stable,$nightly,$dev,$nightly,$stable,$dev,$stable) {
        & $tool use $tag | Out-Null
        Assert-Selected $tag
    }
    'Stable, Nightly and Developer switched offline in both directions.'
    $report=(& $tool doctor) -join ' '
    if ($report -notmatch 'HaloCord 2026.12.20.0400-111111111111' -or $report -notmatch "Portable build $stable selected" -or
        $report -match 'do-not-print|HaloCord-test-') { throw 'Unexpected portable report' }
    Expect-Failure {& $tool use '../invalid'} 'exact release'
    Expect-Failure {& $tool install beta} 'Unknown channel'
    $fixtureNetwork=$true
    $before=@(Get-PortableSnapshot)

    $devLoader="$builds/$dev/phoenix.dll"
    [IO.File]::WriteAllText($devLoader,'')
    $withEmptyLoader=@(Get-PortableSnapshot)
    Expect-Failure {& $tool use $dev} 'Empty .*phoenix.dll'
    Expect-Failure {& $tool install developer} 'Existing files differ'
    Assert-PortableSnapshot $withEmptyLoader 'attempts to select or replace a damaged build'
    [IO.File]::WriteAllText($devLoader,"$dev phoenix.dll")
    Assert-PortableSnapshot $before 'restoring the Developer fixture'

    $fixtures[$next]=New-Fixture $next
    $fixtures[$next].Published='2026-12-21'
    $downloadFailure=$true
    Expect-Failure {& $tool install nightly} 'download interrupted'
    $downloadFailure=$false
    Assert-PortableSnapshot $before 'an interrupted download'

    $fixtures[$next].Bytes++
    Expect-Failure {& $tool install nightly} 'does not match'
    $fixtures[$next].Bytes--
    Assert-PortableSnapshot $before 'a size mismatch'

    $intact=$fixtures[$next]
    $savedHash=$intact.Hash
    $intact.Hash='0'*64
    Expect-Failure {& $tool install nightly} 'does not match'
    $intact.Hash=$savedHash
    Assert-PortableSnapshot $before 'a checksum mismatch'

    $fixtures[$next]=New-Fixture 'invalid-package' -Broken
    $fixtures[$next].Published='2026-12-21'
    Expect-Failure {& $tool install nightly} 'Invalid phoenix.dll'
    Assert-PortableSnapshot $before 'a malformed ZIP'

    $fixtures[$next]=$intact
    $changeLock=[IO.FileStream]::new("$builds/changing.lock",[IO.FileMode]::CreateNew,[IO.FileAccess]::ReadWrite,
        [IO.FileShare]::None,1,[IO.FileOptions]::DeleteOnClose)
    try {
        Expect-Failure {& $tool install nightly} 'Could not lock the portable builds'
        Expect-Failure {& $tool use $nightly} 'Could not lock the portable builds'
        Expect-Failure {& $tool remove $stable} 'Could not lock the portable builds'
    } finally { $changeLock.Dispose() }
    Assert-PortableSnapshot $before 'a conflicting portable build change'

    $selectionLock=[IO.File]::Open("$builds/current.txt",[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::ReadWrite)
    try {
        Expect-Failure {& $tool use $nightly} 'Could not save the portable selection'
        Expect-Failure {& $tool install nightly} 'Could not save the portable selection'
    } finally { $selectionLock.Dispose() }
    Assert-PortableSnapshot $before 'a locked selection file'
    Assert-Selected $stable
    'Interrupted, corrupt and blocked updates preserved the selected build and existing files.'

    & $tool install nightly
    Assert-Selected $next
    & $tool use $stable | Out-Null
    Assert-Selected $stable
    & $tool remove $stable
    if ([IO.File]::ReadAllText("$builds/$stable/notes.txt") -cne 'keep build notes' -or
        [IO.File]::ReadAllText("$installed/preferences.txt") -cne 'keep profile choice' -or
        (Test-Path -LiteralPath "$builds/current.txt")) { throw 'Removal changed the saved choices' }
    & $tool use $nightly
    & $tool remove $nightly
    if (Test-Path -LiteralPath "$builds/$nightly") { throw 'Removal left files behind' }
    Expect-Failure {& $tool run} 'Install or select'
    'Offline retry, repair report and removal checks passed. Saved choices survived.'
} finally {
    $env:LOCALAPPDATA=$prior
    if ((Split-Path $testRoot -Leaf) -cmatch '^HaloCord-test-[a-f0-9]{32}$' -and
        (Split-Path ([IO.Path]::GetFullPath($testRoot)) -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\','/') -and
        (Test-Path -LiteralPath $testRoot)) {
        Remove-Item -LiteralPath $testRoot -Recurse -Force
    }
}
