#Requires -Version 7.2
<#
.SYNOPSIS
Benchmarks real HaloCord Wasm plugins in one offline Windows test host.
.DESCRIPTION
Supply an existing Phoenix source tree with crates/plugin-harness, a trusted
stand-in DLL and its Windows events fixture, and trusted Wasm plus index.json
from the same catalogue build. Building requires Rust, MSVC and clang-cl.
Cargo uses the local cache in offline mode. Use -TargetDirectory to reuse
an existing private build cache across benchmark runs.
Pass a comma-separated list to -ExcludePlugins for a fixed workload.
Each run starts a fresh process and profile. The Windows file cache is warm.
Startup is timed in-process through readiness, including Wasm reads and
compilation. Each event discards 20 warm-up samples. Gateway and composer
timings include settling the plugin work. Send measures the synchronous hook.
Run both revisions under the same load, toolchain, Cargo profile and catalogue.
Use -IncludeCachedDm to repeat the plugin workload with a synthetic private
channel and notification settings tables. No real Discord data is read.
Use -IncludeWarmStart to time another process after the initial compile.
Only the Wasm code cache from that run is carried across.
.EXAMPLE
python 'H:/System Configuration/agent-tools/LoadGate/heavy.py' run --wait 60 --reason 'HaloCord plugin benchmark' -- pwsh -NoProfile -File '.\scripts\bench-plugins.ps1'
#>
[CmdletBinding()]
param(
    [string] $HarnessSource = (Join-Path $env:TEMP 'hc-functional-1219/latest'),
    [string] $StandIn = (Join-Path $env:TEMP 'hc-devflow20/Check/stand_in.dll'),
    [string] $Events = (Join-Path $env:TEMP 'hc-devflow20/Check/windows.events'),
    [string] $Plugins = (Join-Path $env:TEMP 'hc-devflow20/ports2'),
    [string] $OutputDirectory = (Join-Path $env:TEMP ('hc-plugins-' + [guid]::NewGuid())),
    [string] $TargetDirectory,
    [string] $RuntimeVersion = $env:SUNBIRD_VERSION,
    [ValidateSet('dev', 'dev-fast', 'release')] [string] $Profile = 'dev-fast',
    [ValidateRange(1, 20)] [int] $Runs = 3,
    [ValidateRange(1, 5000)] [int] $Samples = 200,
    [ValidateRange(101, 5000)] [int] $PluginCount = 5000,
    [string] $ExcludePlugins = '',
    [switch] $RequireCleanLoad,
    [switch] $IncludeCachedDm,
    [switch] $IncludeWarmStart
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'The benchmark uses the Windows test host.' }
$HarnessSource = (Resolve-Path -LiteralPath $HarnessSource).ProviderPath
# The copied build tree has no Git metadata. An unstamped runtime rejects
# plugins with a minimum version before they reach the plugin registry.
if (!$RuntimeVersion -and (Test-Path -LiteralPath (Join-Path $HarnessSource '.git'))) {
    $revision = git -C $HarnessSource log -1 --no-show-signature --format=%ct-%H
    if ($LASTEXITCODE -or $revision -notmatch '^(\d+)-([0-9a-f]{12})[0-9a-f]+$') { throw 'Cannot identify the harness source.' }
    $RuntimeVersion = [DateTimeOffset]::FromUnixTimeSeconds([long]$Matches[1]).UtcDateTime.ToString('yyyy.MM.dd.HHmm') + '-' + $Matches[2]
}
if (!$RuntimeVersion) {
    Write-Warning 'Unversioned source. Use -RuntimeVersion with the actual build stamp to test version-gated plugins.'
    $RuntimeVersion = '0'
}
$StandIn = (Resolve-Path -LiteralPath $StandIn).ProviderPath
$Events = (Resolve-Path -LiteralPath $Events).ProviderPath
$Plugins = (Resolve-Path -LiteralPath $Plugins).ProviderPath
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Choose a new output directory.' }
if ($OutputDirectory.StartsWith($HarnessSource.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Place the output outside the harness source.'
}
$llvm = Join-Path $env:ProgramFiles 'LLVM/bin'
if (!(Get-Command clang-cl -CommandType Application -ErrorAction SilentlyContinue) -and
    !(Test-Path -LiteralPath (Join-Path $llvm 'clang-cl.exe') -PathType Leaf)) {
    throw 'Install LLVM or put clang-cl on PATH to build the Windows test host.'
}
$indexPath = Join-Path $Plugins 'index.json'
$index = Get-Content -LiteralPath $indexPath -Raw -Encoding utf8 | ConvertFrom-Json
$entries = @($index | Where-Object format -EQ wasm | Sort-Object name)
$seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$selected = [Collections.Generic.List[object]]::new()
$excluded = [Collections.Generic.List[string]]::new()
$requestedExclusions = $ExcludePlugins.Split(',', ([StringSplitOptions]::RemoveEmptyEntries -bor [StringSplitOptions]::TrimEntries))
foreach ($entry in $entries) {
    if ($entry.name -cnotmatch '^hc-[a-z0-9]+(?:-[a-z0-9]+)*$' -or !$seen.Add($entry.name)) {
        throw "Invalid or repeated catalogue name: $($entry.name)"
    }
    $path = Join-Path $Plugins "$($entry.name).wasm"
    $file = Get-Item -LiteralPath $path
    if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked plugin: $($entry.name)" }
    $bytes = [IO.File]::ReadAllBytes($file.FullName)
    $sha = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
    if ($sha -ne $entry.sha256) { throw "Catalogue hash mismatch: $($entry.name)" }
    # HTTP and Discord API calls use the harness recorder. Exclude plugins
    # that import native code or a direct socket outside that recorder.
    if ([Text.Encoding]::Latin1.GetString($bytes) -cmatch 'sunbird:plugin/native|websocket-connect') {
        $excluded.Add($entry.name)
    } elseif ($entry.name -notin $requestedExclusions -and $selected.Count -lt $PluginCount) {
        $selected.Add(@{ name = $entry.name; sha256 = $sha; bytes = $bytes })
    }
}
foreach ($name in $requestedExclusions) {
    if (!$seen.Contains($name)) { throw "Unknown excluded plugin: $name" }
}
if ($selected.Count -le 100) { throw "Found only $($selected.Count) eligible Wasm plugins." }

$source = Join-Path $OutputDirectory 'source'
$staged = Join-Path $OutputDirectory 'plugins'
$empty = Join-Path $OutputDirectory 'empty'
$profiles = Join-Path $OutputDirectory 'profiles'
$fixtures = Join-Path $OutputDirectory 'fixtures'
$null = New-Item -ItemType Directory -Path $source, $staged, $empty, $profiles, $fixtures
foreach ($entry in $selected) {
    [IO.File]::WriteAllBytes((Join-Path $staged "$($entry.name).wasm"), $entry.bytes)
}
$dllAsset = Join-Path $fixtures 'stand_in.dll'
$eventAsset = Join-Path $fixtures 'windows.events'
Copy-Item -LiteralPath $StandIn -Destination $dllAsset
Copy-Item -LiteralPath $Events -Destination $eventAsset
# Copy the relevant source, never the original target directory or profile.
foreach ($part in '.cargo', 'crates', 'wit', 'web', 'Cargo.toml', 'Cargo.lock', 'LICENSE', 'README.md') {
    Copy-Item -LiteralPath (Join-Path $HarnessSource $part) -Destination $source -Recurse
}
$harness = Join-Path $source 'crates/plugin-harness/src'
$sessionPath = Join-Path $harness 'session.rs'
$session = Get-Content -LiteralPath $sessionPath -Raw -Encoding utf8
$session = $session.Replace("`r`n", "`n")
$sessionRoot = 'let files = env::temp_dir().join(format!("halocord-harness-{}", std::process::id()));'
if (!$session.Contains($sessionRoot)) { throw 'Cannot locate the disposable session directory.' }
$session = $session.Replace($sessionRoot, 'let files = env::temp_dir().join("benchmark");')
$header = '   fn open(paths: &Paths, host: Host, bundled: Vec<(String, Vec<u8>)>) -> Result<Self, Error> {'
$cache = '      fs::write(store.join("cache.sqlite"), []).map_err(made)?;'
$toggle = '      session.turn(true)?;'
foreach ($anchor in $header, $cache, $toggle) {
    if (!$session.Contains($anchor)) { throw 'This harness source needs a benchmark adapter update.' }
}
$prepare = @'
      if env::var_os("HC_BENCH_DM").is_some() {
         let database = store.join("cache.sqlite");
         let row = crate::cache::Row(
            crate::cache::Table::Channels,
            crate::cache::key_in(0, 42),
            serde_json::json!({"id":"42", "type":1, "name":"Offline DM"}).to_string(),
         );
         crate::cache::write(&database, &[row])
            .and_then(|()| rusqlite::Connection::open(&database))
            .and_then(|db| db.execute_batch(
               "CREATE TABLE user_guild_settings (k TEXT PRIMARY KEY NOT NULL, v BLOB NOT NULL);
                CREATE TABLE user_settings_proto (k TEXT PRIMARY KEY NOT NULL, v BLOB NOT NULL);"
            ))
            .map_err(|e| made(std::io::Error::other(e)))?;
      }
      fs::create_dir_all(&home).map_err(made)?;
      let enabled: Vec<_> = bundled.iter().map(|(name, _)| name).collect();
      let choices = serde_json::json!({ "enabled": enabled });
      fs::write(home.join("plugins.json"), choices.to_string()).map_err(made)?;
'@
# Seed settings once so startup measures enabled plugins from a saved profile,
# without rewriting the choices file for every plugin switch.
$session = $session.Replace($header, $header.Replace('fn open', 'pub(crate) fn open'))
$session = $session.Replace($cache, "$cache`n$prepare")
$session = $session.Replace("$toggle`n", '')
$receive = '      let taken = unsafe { (self.receive)(frame.as_ptr(), frame.len()) };'
if (!$session.Contains($receive)) { throw 'This harness source needs a dispatch benchmark adapter update.' }
$session = $session.Replace($receive, '      let taken = self.bench_dispatch(frame);')
$dispatch = @'
   pub(crate) fn bench_dispatch(&self, frame: &str) -> bool {
      // SAFETY: the stand-in reads frame.len() bytes and keeps none.
      unsafe { (self.receive)(frame.as_ptr(), frame.len()) }
   }

'@
$session = $session.Replace('   /// The oldest payload', "$dispatch`n   /// The oldest payload")
Set-Content -LiteralPath $sessionPath -Value $session -Encoding utf8
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'bench-plugins.rs') -Destination (Join-Path $harness 'bench_plugins.rs')
Add-Content -LiteralPath (Join-Path $harness 'lib.rs') -Value "`npub mod bench_plugins;" -Encoding utf8
$bin = Join-Path $harness 'bin'
$null = New-Item -ItemType Directory -Force -Path $bin
Set-Content -LiteralPath (Join-Path $bin 'hc-plugin-bench.rs') -Encoding utf8 -Value @'
fn main() -> Result<(), Box<dyn std::error::Error>> {
   plugin_harness::bench_plugins::run()
}
'@

$target = if ($TargetDirectory) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDirectory)
} else {
    Join-Path $OutputDirectory 'target'
}
$provenance = [ordered]@{
    runtime_version = $RuntimeVersion
    rust = (& rustc --version)
    cargo_profile = $Profile
    cargo_lock_sha256 = (Get-FileHash -LiteralPath (Join-Path $source 'Cargo.lock')).Hash
    runtime_source_sha256 = (Get-FileHash -LiteralPath (Join-Path $source 'crates/runtime/src/lib.rs')).Hash
    stand_in_sha256 = (Get-FileHash -LiteralPath $dllAsset).Hash
    events_sha256 = (Get-FileHash -LiteralPath $eventAsset).Hash
    index_sha256 = (Get-FileHash -LiteralPath $indexPath).Hash
    selected = @($selected | ForEach-Object { @{ name = $_.name; sha256 = $_.sha256 } })
    excluded_direct_imports = $excluded.ToArray()
    excluded_by_request = $requestedExclusions
}
$resultPath = Join-Path $OutputDirectory 'results.json'
$report = [ordered]@{ inputs = $provenance; runs = @() }
$report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $resultPath -Encoding utf8
$originalPath = $env:PATH
$originalVersion = $env:SUNBIRD_VERSION
Push-Location -LiteralPath $source
try {
    $env:SUNBIRD_VERSION = $RuntimeVersion
    if (!(Get-Command clang-cl -CommandType Application -ErrorAction SilentlyContinue)) {
        $env:PATH = "$llvm;$originalPath"
    }
    & cargo build --locked --offline --jobs 2 --target-dir $target --profile $Profile -p plugin-harness --bin hc-plugin-bench
    if ($LASTEXITCODE) { throw "Offline test host build exited with code $LASTEXITCODE." }
}
finally {
    $env:SUNBIRD_VERSION = $originalVersion
    $env:PATH = $originalPath
    Pop-Location
}
$profileDirectory = if ($Profile -eq 'dev') { 'debug' } else { $Profile }
$exe = Join-Path $target "$profileDirectory/hc-plugin-bench.exe"
$provenance.benchmark_exe_sha256 = (Get-FileHash -LiteralPath $exe).Hash
$workloads = @('empty', 'plugins')
if ($IncludeWarmStart) { $workloads += 'plugins-warm' }
if ($IncludeCachedDm) { $workloads += 'plugins-cached-dm' }
for ($run = 1; $run -le $Runs; $run++) {
    foreach ($workload in $workloads) {
        $argument = if ($workload -eq 'empty') { $empty } else { $staged }
        $start = [Diagnostics.ProcessStartInfo]::new($exe)
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.WorkingDirectory = $OutputDirectory
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        $profileRoot = Join-Path $profiles "$run-$workload"
        $null = New-Item -ItemType Directory -Path $profileRoot
        if ($workload -eq 'plugins-warm') {
            $compiled = Join-Path $profiles "$run-plugins/benchmark/halocord/cache/wasm"
            if (!(Get-ChildItem -LiteralPath $compiled -File -Recurse | Select-Object -First 1)) {
                throw 'The preceding run produced no compiled plugins.'
            }
            $destination = New-Item -ItemType Directory -Path "$profileRoot/benchmark/halocord/cache"
            Copy-Item -LiteralPath $compiled -Destination $destination.FullName -Recurse
        }
        $start.Environment['TEMP'] = $profileRoot
        $start.Environment['TMP'] = $profileRoot
        [void]$start.Environment.Remove('HC_BENCH_DM')
        if ($workload -eq 'plugins-cached-dm') { $start.Environment['HC_BENCH_DM'] = '1' }
        foreach ($value in $dllAsset, $eventAsset, $argument, [string]$Samples) {
            $start.ArgumentList.Add($value)
        }
        $process = [Diagnostics.Process]::Start($start)
        try {
            $stdout = $process.StandardOutput.ReadToEndAsync()
            $stderr = $process.StandardError.ReadToEndAsync()
            if (!$process.WaitForExit(180000)) { throw "Timed out on run $run ($workload)." }
            if ($process.ExitCode) { throw "Run $run ($workload) failed. $($stderr.Result)" }
            $result = $stdout.Result | ConvertFrom-Json -AsHashtable
        }
        finally {
            if (!$process.HasExited) { $process.Kill($true); $process.WaitForExit() }
            $process.Dispose()
        }
        $result.run = $run
        $result.workload = $workload
        $report.runs += $result
        $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $resultPath -Encoding utf8
        Write-Output ("{0} {1}: {2} on, {3:N2} ms startup, {4:N1} MiB working set at ready" -f
            $run, $workload, $result.enabled, $result.startup_ms, ($result.ready_memory.working_set_bytes / 1MB))
        if ($result.errors.Count) {
            Write-Warning ("Run $run ($workload): " + ($result.errors -join '; '))
        }
        $expected = if ($workload -eq 'empty') { 0 } else { $selected.Count }
        if (($RequireCleanLoad -and ($result.errors.Count -or $result.unsupported.Count -or $result.enabled -ne $expected)) -or
            ($workload -ne 'empty' -and $result.enabled -le 100)) {
            throw "Run $run ($workload) did not load the intended workload. Inspect $resultPath."
        }
    }
}
Write-Output $resultPath
