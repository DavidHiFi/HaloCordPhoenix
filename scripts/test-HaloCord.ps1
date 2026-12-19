#Requires -Version 5.1
# Offline test. No real downloads or apps are launched.
$ErrorActionPreference='Stop'
$tool=Join-Path $PSScriptRoot 'HaloCord.ps1'
$prior=$env:LOCALAPPDATA
$testRoot=Join-Path ([IO.Path]::GetTempPath()) ('HaloCord-test-'+[guid]::NewGuid().ToString('N'))
$fixture=Join-Path $testRoot 'payload'
$sample=Join-Path $testRoot 'fixture.zip'
$stable='halocord-111111111111'
$nightly='nightly-222222222222'
$dev='developer-333333333333'
function Invoke-RestMethod {
    param($Uri,$TimeoutSec,$UserAgent)
    if ($Uri -notlike 'https://api.github.com/repos/DavidHiFi/HaloCordPhoenix/releases*') { throw 'Wrong repository' }
    foreach($name in @($stable,$nightly,$dev)){
        if($Uri.EndsWith('/latest') -and $name -ne $stable){continue}
        if($Uri.Contains('/tags/') -and !$Uri.EndsWith('/'+$name)){continue}
        [pscustomobject]@{tag_name=$name;draft=$false;prerelease=($name -ne $stable);published_at='2026-12-20'
            assets=@([pscustomobject]@{name='HaloCordPhoenix-Windows-x64.zip';digest="sha256:$expected";size=(Get-Item $sample).Length})}
    }
}
function Invoke-WebRequest {
    param($Uri,[switch]$UseBasicParsing,$OutFile,$TimeoutSec)
    if ($Uri -notlike 'https://github.com/DavidHiFi/HaloCordPhoenix/releases/download/*/HaloCordPhoenix-Windows-x64.zip'){throw 'Wrong asset'}
    Copy-Item -LiteralPath $sample -Destination $OutFile
}
function Expect-Failure([scriptblock]$Test,[string]$Message){
    try{& $Test|Out-Null}catch{if($_.Exception.Message -match $Message){return};throw}
    throw "Expected error matching $Message"
}
try{
    [void][IO.Directory]::CreateDirectory($fixture)
    $env:LOCALAPPDATA=$testRoot
    foreach($file in 'HaloCordPhoenix.exe','phoenix.dll','version.txt'){[IO.File]::WriteAllText((Join-Path $fixture $file),'fixture')}
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($fixture,$sample)
    $expected=(Get-FileHash $sample).Hash.ToLowerInvariant()
    $builds=Join-Path $testRoot 'HaloCordBuilds'
    $empty=(& $tool doctor) -join ' '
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
    if(@(& $tool list).Count -ne 3){throw 'Not all builds were listed'}
    & $tool install stable
    & $tool install $nightly
    & $tool install nightly
    & $tool use $stable
    $report=(& $tool doctor) -join ' '
    if ($report -notmatch 'HaloCord 2026.12.20.0400-111111111111' -or $report -notmatch "Portable build $stable selected" -or
        $report -match 'do-not-print|HaloCord-test-') { throw 'Unexpected portable report' }
    Expect-Failure {& $tool use '../invalid'} 'exact release'
    Expect-Failure {& $tool install beta} 'Unknown channel'
    $expected='0'*64
    Expect-Failure {& $tool install developer} 'does not match'
    if((Get-Content "$builds/current.txt" -Raw) -ne $stable -or (Test-Path "$builds/$dev")){throw 'Failed install changed selection'}
    [IO.File]::WriteAllText("$builds/$stable/notes.txt",'keep')
    & $tool remove $stable
    if(!(Test-Path "$builds/$stable/notes.txt") -or (Test-Path "$builds/current.txt")){throw 'Bad cleanup'}
    & $tool use $nightly
    & $tool remove $nightly
    Expect-Failure {& $tool run} 'Install or select'
    'Offline build selection, SHA-256 and removal checks passed.'
} finally {
    $env:LOCALAPPDATA=$prior
    if((Split-Path $testRoot -Leaf) -match '^HaloCord-test-[a-f0-9]{32}$' -and (Test-Path $testRoot)){
        Remove-Item -LiteralPath $testRoot -Recurse -Force
    }
}
