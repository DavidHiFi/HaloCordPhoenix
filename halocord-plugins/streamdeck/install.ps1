<#
Installs HaloCord for Discord Phoenix on this PC:
  1. copies hc-deck.js into HaloCord's plugins folder (it loads the next time Discord starts),
  2. waits until you are out of any voice call (Stream Deck is never restarted mid-call),
  3. closes Stream Deck, moves the retired Yapfast and Fake Voice plugins aside (kept, not deleted),
  4. copies in the new plugin, points your keys at it (each page backed up first),
  5. starts Stream Deck again in the tray and checks the plugin log shows it connected.

  powershell -NoProfile -File install.ps1                  install now if no call, else stop
  powershell -NoProfile -File install.ps1 -WaitForCallEnd  wait (checks every minute) for the call to end
  powershell -NoProfile -File install.ps1 -Undo <stamp>    put everything back from that install
Writes its log to %APPDATA%\HaloCord-Deck\install.log.
#>
param(
  [switch]$WaitForCallEnd,
  [double]$MaxHours = 24,
  [int]$QuietMinutes = 2,
  [string]$Undo = '',
  [switch]$SkipSunbird
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$deck = Join-Path $env:APPDATA 'Elgato\StreamDeck'
$plugins = Join-Path $deck 'Plugins'
$exe = Join-Path $env:ProgramFiles 'Elgato\StreamDeck\StreamDeck.exe'
$dataDir = Join-Path $env:APPDATA 'HaloCord-Deck'
$log = Join-Path $dataDir 'install.log'
$retired = @('com.davidhifi.yapfast.sdPlugin', 'com.davidhifi.fakevoice.sdPlugin')
$newName = 'com.davidhifi.halocord.sdPlugin'
New-Item -ItemType Directory -Force $dataDir | Out-Null

function Write-Log([string]$text) {
  $line = '{0} {1}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $text
  Add-Content -Path $log -Value $line -Encoding utf8
  Write-Output $line
}

# In a call = Discord holds a non-loopback UDP socket (voice and Go Live media).
function Test-InCall {
  $ids = @(Get-Process Discord -ErrorAction SilentlyContinue | ForEach-Object Id)
  if (-not $ids) { return $false }
  $udp = Get-NetUDPEndpoint -ErrorAction SilentlyContinue |
    Where-Object { $ids -contains $_.OwningProcess -and $_.LocalAddress -notin @('127.0.0.1', '::1') }
  return [bool]$udp
}

function Stop-StreamDeck {
  $p = Get-Process StreamDeck -ErrorAction SilentlyContinue
  if ($p) {
    $p | Stop-Process -Force
    $p | Wait-Process -Timeout 20 -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
    Write-Log 'Stream Deck closed'
  }
}

# Started through Windows' process service so it lives on after this script, in the tray, no window.
function Start-StreamDeck {
  if (-not (Test-Path $exe)) { Write-Log "Stream Deck not found at $exe"; return }
  $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = "`"$exe`" --runinbk" }
  Write-Log "Stream Deck started in the tray (result $($r.ReturnValue), pid $($r.ProcessId))"
}

function Copy-Sunbird {
  $target = Join-Path $env:LOCALAPPDATA 'DiscordPhoenix\sunbird\plugins'
  if (-not (Test-Path $target)) { Write-Log "HaloCord plugins folder missing: $target"; return }
  $source = Join-Path (Split-Path -Parent $here) 'plugins\hc-deck\hc-deck.js'
  $dest = Join-Path $target 'hc-deck.js'
  if (Test-Path $dest) { Copy-Item $dest "$dest.bak-$(Get-Date -Format 'yyyyMMdd-HHmm')" -Force }
  Copy-Item $source $dest -Force
  Write-Log 'hc-deck.js copied into HaloCord (loads the next time Discord starts)'
}

function Wait-Connected([datetime]$since) {
  $deckLog = Join-Path $dataDir 'deck.log'
  for ($i = 0; $i -lt 30; $i++) {
    Start-Sleep -Seconds 2
    if ((Test-Path $deckLog) -and (Get-Item $deckLog).LastWriteTime -gt $since) {
      $lines = Get-Content $deckLog -Tail 20 -Encoding utf8 | Where-Object { $_ -match 'started|listening|Stream Deck' }
      if ($lines) { $lines | ForEach-Object { Write-Log "plugin: $_" }; return $true }
    }
  }
  Write-Log 'plugin did not write its log within 60 seconds'
  return $false
}

if ($Undo) {
  Write-Log "undo $Undo"
  Stop-StreamDeck
  & node (Join-Path $here 'repoint.js') undo $Undo | ForEach-Object { Write-Log $_ }
  $keep = Join-Path $deck "RetiredPlugins\$Undo"
  Remove-Item (Join-Path $plugins $newName) -Recurse -Force -ErrorAction SilentlyContinue
  foreach ($name in $retired) {
    if (Test-Path (Join-Path $keep $name)) { Move-Item (Join-Path $keep $name) $plugins; Write-Log "put back $name" }
  }
  Start-StreamDeck
  exit 0
}

if (-not $SkipSunbird) { Copy-Sunbird }

$deadline = (Get-Date).AddHours($MaxHours)
$quietSince = $null
while ($true) {
  if (Test-InCall) {
    $quietSince = $null
    if (-not $WaitForCallEnd) { Write-Log 'in a voice call: Stream Deck left alone, run again with -WaitForCallEnd'; exit 75 }
    if ((Get-Date) -gt $deadline) { Write-Log "still in a call after $MaxHours hours: gave up, nothing changed"; exit 75 }
    Start-Sleep -Seconds 60
    continue
  }
  if (-not $quietSince) { $quietSince = Get-Date }
  if (-not $WaitForCallEnd -or ((Get-Date) - $quietSince).TotalMinutes -ge $QuietMinutes) { break }
  Start-Sleep -Seconds 30
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmm'
Write-Log "install $stamp (no voice call)"
Stop-StreamDeck
$keep = Join-Path $deck "RetiredPlugins\$stamp"
foreach ($name in $retired) {
  $from = Join-Path $plugins $name
  if (Test-Path $from) {
    New-Item -ItemType Directory -Force $keep | Out-Null
    Move-Item $from $keep
    Write-Log "moved $name to RetiredPlugins\$stamp"
  }
}
$dest = Join-Path $plugins $newName
Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item (Join-Path $here $newName) $dest -Recurse -Force
Write-Log "copied $newName"
& node (Join-Path $here 'repoint.js') apply $stamp | Select-Object -Last 1 | ForEach-Object { Write-Log $_ }
$started = Get-Date
Start-StreamDeck
if (Wait-Connected $started) { Write-Log "done. Undo with: install.ps1 -Undo $stamp"; exit 0 }
exit 1
