<#
.SYNOPSIS
Writes the update feed for a built phoenix.dll, and can publish both as a GitHub release.

.DESCRIPTION
HaloCord's in-app updater (crates/runtime-desktop/src/halocord_update.rs) reads
halocord-update.json: { build, url, sha256, size }. It installs a build only when its
halocord-build marker is newer than the running one, the size and SHA-256 match, and the
download carries the marker the feed names.

Without -Publish this only writes phoenix.dll and halocord-update.json to -OutDir, which also
serves as a local test feed: put the json's full path in halocord-feed.txt in HaloCord's home
(%LOCALAPPDATA%\DiscordPhoenix\sunbird) and the running client takes it on its next check.

With -Publish it uploads both to a release on -Repo, which the default feed
(releases/latest/download/halocord-update.json) then serves. HaloCord is EUPL-1.2: publish the
matching source alongside any binary release.

.EXAMPLE
.\scripts\halocord-publish.ps1 -Dll target\release\phoenix.dll -OutDir D:\feed
.\scripts\halocord-publish.ps1 -Dll target\release\phoenix.dll -OutDir D:\feed -Publish
#>
[CmdletBinding()]
param(
   [Parameter(Mandatory)] [string]$Dll,
   [Parameter(Mandatory)] [string]$OutDir,
   [switch]$Publish,
   [string]$Repo = "DavidHiFi/HaloCordPhoenix"
)
$ErrorActionPreference = "Stop"

$bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Dll))
$text = [Text.Encoding]::ASCII.GetString($bytes)
$found = [regex]::Match($text, 'halocord-build:([\w.-]+);')
if (-not $found.Success) { throw "$Dll has no halocord-build marker (built before the HaloCord updater?)" }
$build = $found.Groups[1].Value
if ($build -notmatch '^\d{12}-') { throw "$Dll's build '$build' has no timestamp, so no client would take it" }
if (-not [regex]::IsMatch($text, 'phoenix-version:[\w.-]+;')) { throw "$Dll has no phoenix-version marker" }

New-Item -ItemType Directory -Force $OutDir | Out-Null
$out = Join-Path $OutDir "phoenix.dll"
[IO.File]::WriteAllBytes($out, $bytes)
$sha = [BitConverter]::ToString([Security.Cryptography.SHA256]::HashData($bytes)).Replace("-", "").ToLowerInvariant()
$feed = [ordered]@{ build = $build; url = "phoenix.dll"; sha256 = $sha; size = $bytes.Length }
$json = Join-Path $OutDir "halocord-update.json"
[IO.File]::WriteAllText($json, ($feed | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
Write-Host "Build $build, $($bytes.Length) bytes, sha256 $sha"
Write-Host "Feed: $json"

if (-not $Publish) { return }
$tag = "build-$build"
& gh release create $tag $out $json --repo $Repo --title "HaloCord build $build" --notes "HaloCord loader build $build." --latest
if ($LASTEXITCODE -ne 0) { throw "gh release create failed ($LASTEXITCODE)" }
Write-Host "Published $tag to $Repo"
