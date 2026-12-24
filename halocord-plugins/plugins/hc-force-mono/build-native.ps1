# Builds the native library Force Mono and Stereo Guard share (x86-64 Windows), writes its
# SHA-256 to native.sha256 for both plugins to pin, and saves the library in Sunbird's home as
# native/<sha256>.dll, where Sunbird looks before it would download anything. Nothing is uploaded.
param(
    # Sunbird's home, as its Windows launcher uses it.
    [string] $SunbirdHome = "$env:LOCALAPPDATA\DiscordPhoenix\sunbird"
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path "$here\..\..").Path

# Outside plugins/ so the wasm-only cargo config there doesn't apply.
cargo build --release --locked --manifest-path "$here\native\Cargo.toml" --target-dir "$root\target\native"
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$lib = Join-Path $root "target\native\release\hc_force_mono_native.dll"
$sum = (Get-FileHash $lib -Algorithm SHA256).Hash.ToLowerInvariant()
Set-Content (Join-Path $here "native.sha256") $sum -Encoding ascii -NoNewline

$native = Join-Path $SunbirdHome "native"
New-Item -ItemType Directory -Force $native | Out-Null
Copy-Item $lib (Join-Path $native "$sum.dll") -Force
Write-Host "native library $sum saved to $native\$sum.dll"
