# Builds hc-stereo-loader's native library for this machine (x86-64 Windows) from 99f9's
# PhoenixStereo hook, writes its SHA-256 to native.sha256 for the plugin to pin, and saves the
# library in Sunbird's home as native/<sha256>.dll, where Sunbird looks before it would download
# anything. Nothing is uploaded.
# Then run `cargo hcs build hc-stereo-loader` and `cargo hcs install hc-stereo-loader`.
param(
    # 99f9's PhoenixStereo checkout; the hook is built from here. Empty means the PhoenixStereo
    # folder beside this repo, or $env:PHOENIX_STEREO_DIR when that is set.
    [string] $PhoenixStereo = "",
    # Sunbird's home, as its Windows launcher uses it.
    [string] $SunbirdHome  = "$env:LOCALAPPDATA\DiscordPhoenix\sunbird"
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $PhoenixStereo) {
    $PhoenixStereo = if ($env:PHOENIX_STEREO_DIR) { $env:PHOENIX_STEREO_DIR } else { Join-Path $here "..\..\..\PhoenixStereo" }
}
$root = (Resolve-Path "$here\..\..").Path

# 1. Build 99f9's hook from source and put it where the native crate embeds it.
cargo build --release -p phoenix-stereo-hook --manifest-path "$PhoenixStereo\Cargo.toml"
$hook = Join-Path $PhoenixStereo "target\release\phoenix_stereo_hook.dll"
New-Item -ItemType Directory -Force (Join-Path $here "native\vendor") | Out-Null
Copy-Item $hook (Join-Path $here "native\vendor\phoenix_stereo_hook.dll") -Force

# 2. Build the wrapper for this machine, outside plugins/ so the wasm-only cargo config there
#    doesn't apply.
cargo build --release --manifest-path "$here\native\Cargo.toml" --target-dir "$root\target\native"
$lib = Join-Path $root "target\native\release\hc_stereo_loader_native.dll"
$sum = (Get-FileHash $lib -Algorithm SHA256).Hash.ToLowerInvariant()
Set-Content (Join-Path $here "native.sha256") $sum -Encoding ascii -NoNewline

# 3. Save it where Sunbird looks first; at runtime it writes the hook and its INI beside itself.
$native = Join-Path $SunbirdHome "native"
New-Item -ItemType Directory -Force $native | Out-Null
Copy-Item $lib (Join-Path $native "$sum.dll") -Force
Write-Host "hc-stereo-loader native library $sum saved to $native\$sum.dll"
