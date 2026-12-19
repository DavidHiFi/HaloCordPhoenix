#Requires -Version 5.1
<#
.SYNOPSIS
Keep HaloCord builds side by side without running Setup.
.EXAMPLE
.\HaloCord.ps1 install stable
.\HaloCord.ps1 run
.\HaloCord.ps1 list
.\HaloCord.ps1 install nightly
.\HaloCord.ps1 use halocord-0123456789ab
#>
[CmdletBinding()]
param(
    [Parameter(Position=0)]
    [ValidateSet('list','install','use','run','status','remove','doctor','help')]
    [string]$Action = 'help',
    [Parameter(Position=1)][string]$Build
)
$ErrorActionPreference = 'Stop'
$repo = 'DavidHiFi/HaloCordPhoenix'
$asset = 'HaloCordPhoenix-Windows-x64.zip'
$root = Join-Path $env:LOCALAPPDATA 'HaloCordBuilds'
$current = Join-Path $root 'current.txt'
$tagPattern = '^(halocord|nightly|developer)-[a-f0-9]{12}$'
$files = @('HaloCordPhoenix.exe', 'phoenix.dll', 'version.txt')

function Assert-LocalPath([string]$Path) {
    if ((Test-Path -LiteralPath $Path) -and
        ((Get-Item -Force -LiteralPath $Path).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing a link or junction at $Path"
    }
}

function Get-BuildPath([string]$Tag) {
    if ($Tag -cnotmatch $tagPattern) { throw 'Use an exact release tag from the list.' }
    $path = Join-Path $root $Tag
    Assert-LocalPath $path
    return $path
}

function Read-Selection {
    Assert-LocalPath $current
    if (Test-Path -LiteralPath $current -PathType Leaf) {
        $tag = ([string](Get-Content -LiteralPath $current -Raw)).Trim()
        $null = Get-BuildPath $tag
        return $tag
    }
}

function Get-CompleteBuild([string]$Tag) {
    $path = Get-BuildPath $Tag
    foreach ($name in $files) {
        $file = Join-Path $path $name
        Assert-LocalPath $file
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $file. Install the build first." }
        if ((Get-Item -Force -LiteralPath $file).Length -eq 0) { throw "Empty $file. Move $path aside and reinstall the build." }
    }
    return $path
}

function Select-Build([string]$Tag) {
    $null = Get-CompleteBuild $Tag
    $tmp = Join-Path $root ([guid]::NewGuid().ToString('N'))
    try {
        [IO.File]::WriteAllText($tmp, $Tag)
        Assert-LocalPath $current
        if ([IO.File]::Exists($current)) { [IO.File]::Replace($tmp, $current, [NullString]::Value) }
        else { [IO.File]::Move($tmp, $current) }
    } catch [IO.IOException], [UnauthorizedAccessException] {
        throw "Could not save the portable selection for $Tag. $($_.Exception.Message)"
    } finally {
        if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp }
    }
    "Selected $Tag. Close Discord and run .\HaloCord.ps1 run."
}

function Invoke-BuildChange([scriptblock]$Change) {
    Assert-LocalPath $root
    if (!(Test-Path -LiteralPath $root -PathType Container)) { throw 'Install a portable build first.' }
    $lockPath = Join-Path $root 'changing.lock'
    Assert-LocalPath $lockPath
    try {
        $lock = [IO.FileStream]::new($lockPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::ReadWrite,
            [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
    } catch [IO.IOException] { throw 'Could not lock the portable builds. Wait for the other build change to finish and retry.' }
    try { & $Change } finally { $lock.Dispose() }
}

function Get-Published([string]$Query) {
    $api = "https://api.github.com/repos/$repo/releases"
    if ($Query -ceq 'stable') { $api += '/latest' }
    elseif ($Query -cmatch $tagPattern) { $api += "/tags/$Query" }
    else { $api += '?per_page=100' }
    $data = Invoke-RestMethod -Uri $api -TimeoutSec 30 -UserAgent 'HaloCord-Builds'
    foreach ($entry in ($data | Sort-Object published_at -Descending)) {
        $tag = $entry.tag_name
        if ($entry.draft -ne $false -or $tag -cnotmatch $tagPattern) { continue }
        $channel = $Matches[1]
        if ($channel -eq 'halocord') { $channel = 'stable' }
        if ($entry.prerelease -ne ($channel -ne 'stable')) { continue }
        if ($Query -and $Query -cne $channel -and $Query -cne $tag) { continue }
        $zip = @($entry.assets | Where-Object name -CEQ $asset)
        if ($zip.Count -ne 1 -or $zip[0].digest -cnotmatch '^sha256:([0-9a-f]{64})$' -or
            $zip[0].size -le 0 -or $zip[0].size -gt 128MB) { continue }
        [pscustomobject]@{Channel=$channel; Tag=$tag; Published=$entry.published_at; Bytes=$zip[0].size; Hash=$Matches[1]}
    }
}

function Install-Build($Release) {
    [void][IO.Directory]::CreateDirectory($root)
    $tmp = Join-Path $root ([guid]::NewGuid().ToString('N'))
    $archive = "$tmp.zip"
    try {
        $url = "https://github.com/$repo/releases/download/$($Release.Tag)/$asset"
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -Uri $url -UseBasicParsing -OutFile $archive -TimeoutSec 180
        if ((Get-Item -LiteralPath $archive).Length -ne $Release.Bytes -or
            (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $Release.Hash) {
            throw 'The download does not match GitHub. No build was selected.'
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected archive contents.' }
            [void][IO.Directory]::CreateDirectory($tmp)
            foreach ($name in $files) {
                $entry = $zip.GetEntry($name)
                if (!$entry -or $entry.Length -lt 1 -or $entry.Length -gt 128MB) { throw "Invalid $name in the archive." }
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $tmp $name))
            }
        } finally { $zip.Dispose() }
        Invoke-BuildChange {
            $dest = Get-BuildPath $Release.Tag
            $newBuild = !(Test-Path -LiteralPath $dest)
            if ($newBuild) { [IO.Directory]::Move($tmp, $dest) }
            else {
                foreach ($name in $files) {
                    $target = Join-Path $dest $name
                    Assert-LocalPath $target
                    if (!(Test-Path -LiteralPath $target -PathType Leaf) -or
                        (Get-FileHash -LiteralPath $target).Hash -ne (Get-FileHash -LiteralPath (Join-Path $tmp $name)).Hash) {
                        throw "Existing files differ. Move $dest aside and retry."
                    }
                }
            }
            try { Select-Build $Release.Tag }
            catch {
                if ($newBuild) { [IO.Directory]::Move($dest, $tmp) }
                throw
            }
        }
    } finally {
        if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive }
        if (Test-Path -LiteralPath $tmp) {
            foreach ($name in $files) {
                $file = Join-Path $tmp $name
                if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
            }
            [IO.Directory]::Delete($tmp)
        }
    }
}

# Only report fixed labels and validated versions. Never include a profile
# path, an error record, a command line or the contents of a settings file.
function Get-InstallationReport {
    $local = $env:LOCALAPPDATA
    $homeDir = Join-Path $local 'HaloCordPhoenix'
    $app = Join-Path $local 'DiscordPhoenix\app'
    $regular = Get-ChildItem -Path "$local\Discord\app-*\Discord.exe" -File -ErrorAction Ignore |
        Select-Object -First 1
    if ($regular) { 'Regular Discord found' } else { 'Regular Discord not found in the default folder' }
    if ((Test-Path -LiteralPath "$app\discord_media.exe" -PathType Leaf) -or
        (Test-Path -LiteralPath "$app\discord-packaging.json" -PathType Leaf)) {
        'Phoenix found in its separate folder'
    } else { 'No separate Phoenix found. Use Setup for the first install.' }
    $installed = @($files + 'HaloCordPhoenix-Setup.exe' | Where-Object {
        Test-Path -LiteralPath (Join-Path $homeDir $_) -PathType Leaf
    })
    if (!$installed.Count) {
        if (Test-Path -LiteralPath "$local\Sunbird\sunbird.exe" -PathType Leaf) {
            'Legacy launcher found. HaloCord Setup has not installed a separate copy.'
        } else { 'No installed copy of HaloCord found' }
    }
    elseif ($installed.Count -ne 4) { 'HaloCord files missing. Use Repair in Setup.' }
    else {
        $version = ([string](Get-Content -LiteralPath "$homeDir\version.txt" -TotalCount 1 -ErrorAction Ignore)).Trim()
        if ($version -cmatch '^\d{4}\.\d{2}\.\d{2}\.\d{4}-[a-f0-9]{12}(-(pre|dev)\.\d+)?$') { "HaloCord $version" }
        else { 'HaloCord files found, version unknown' }
    }
    $pending = Get-ChildItem -LiteralPath "$homeDir\discord" -Directory -ErrorAction Ignore |
        Where-Object Name -Match '^(manual|\d+(\.\d+){2,3})$' | Select-Object -First 1
    if ($pending) { 'A Discord update is waiting. Check Setup before changing builds.' }
    try {
        Assert-LocalPath $root
        $tag = Read-Selection
        if (!$tag) { 'No portable build selected' }
        else {
            $null = Get-CompleteBuild $tag
            "Portable build $tag selected"
        }
    } catch { 'Portable selection is incomplete. Select a different build with use TAG.' }
}

if ($Action -ne 'doctor') { Assert-LocalPath $root }
if ($Build -and $Action -notin 'install','use','remove') { throw "Unexpected build for $Action." }
switch ($Action) {
    'help' {
        'HaloCord.ps1 list | install [stable|nightly|developer|TAG] | use TAG | status | doctor | run | remove TAG'
        'Install checks the GitHub download and selects it. Use switches installed builds offline.'
    }
    'doctor' { Get-InstallationReport }
    'list' { Get-Published '' | Select-Object Channel,Tag,Published }
    'install' {
        if (!$Build) { $Build = 'stable' }
        if ($Build -cnotin 'stable','nightly','developer' -and $Build -cnotmatch $tagPattern) { throw 'Unknown channel or tag.' }
        $release = Get-Published $Build | Select-Object -First 1
        if (!$release) { throw "No verified ZIP for $Build. Run .\HaloCord.ps1 list." }
        Install-Build $release
    }
    'status' {
        $selected = Read-Selection
        if (!$selected) { 'No build selected.' }
        else { "Selected $selected" }
        if (Test-Path -LiteralPath $root) {
            Get-ChildItem -LiteralPath $root -Directory | Where-Object Name -CMatch $tagPattern | Select-Object -ExpandProperty Name
        }
    }
    'use' { Invoke-BuildChange { Select-Build $Build } }
    'run' {
        $selected = Read-Selection
        if (!$selected) { throw 'Install or select a build first.' }
        $dir = Get-CompleteBuild $selected
        $launcher = Join-Path $dir 'HaloCordPhoenix.exe'
        $probe = Start-Process -FilePath $launcher -ArgumentList '--check-discord' -WindowStyle Hidden -Wait -PassThru
        if ($probe.ExitCode -eq 3) { throw 'Discord Phoenix is missing. Use HaloCord Setup for the first install.' }
        if ($probe.ExitCode -ne 0) { throw 'This Discord version is unsupported. Your client has not been changed.' }
        & $launcher (Join-Path $dir 'phoenix.dll')
    }
    'remove' {
        Invoke-BuildChange {
            $dir = Get-BuildPath $Build
            if (!(Test-Path -LiteralPath $dir -PathType Container)) { throw 'This build is not installed.' }
            $selected = Read-Selection
            foreach ($name in $files) { Assert-LocalPath (Join-Path $dir $name) }
            foreach ($name in $files) {
                $file = Join-Path $dir $name
                if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
            }
            if ($selected -eq $Build) { Remove-Item -LiteralPath $current }
            if (!(Get-ChildItem -LiteralPath $dir -Force)) { [IO.Directory]::Delete($dir) }
            "Removed $Build. Your Discord profile and other builds are unchanged."
        }
    }
}
