#Requires -Version 5.1
# Disposable Windows machines only. Installs signed Discord and exercises
# HaloCord Setup without a Discord account. No user interaction is needed.
param([Parameter(Mandatory)][string]$Setup,[Parameter(Mandatory)][string]$DiscordSetup,
      [switch]$TestPC,[switch]$Launch,[string]$PreviousSetup)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and !($TestPC -and $env:USERNAME -eq 'tester')){
    throw 'Requires a hosted Windows runner or the disposable tester desktop.'
}
$folder="$env:LOCALAPPDATA\HaloCordPhoenix"
$stock="$env:LOCALAPPDATA\Discord"
$phoenix="$env:LOCALAPPDATA\DiscordPhoenix"
$apps='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\HaloCordPhoenix'
$start=[Environment]::GetFolderPath('Programs')
$setupCopy="$folder\HaloCordPhoenix-Setup.exe"
$updates="$start\HaloCord Updates.lnk"
$shortcut="$start\HaloCord.lnk"
foreach($entry in $folder,$stock,$phoenix,$apps,$updates,$shortcut){
    if(Test-Path -LiteralPath $entry){throw "This machine is not clean: $entry"}
}
function Invoke-Checked([string]$File,[string[]]$Options,[int]$Success=0){
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $p=Start-Process -FilePath $File -ArgumentList $Options -WindowStyle Hidden -PassThru
    if(!$p.WaitForExit(700000)){throw 'Setup timed out'}
    if($p.ExitCode -ne $Success){
        Get-Content "$env:TEMP\HaloCordPhoenix-Setup.log" -ErrorAction SilentlyContinue
        throw "Unexpected exit $($p.ExitCode) for $Options"
    }
    "$Options passed in $($timer.ElapsedMilliseconds) ms"
}
function Get-DiscordState {
    $rows=@()
    foreach($path in $originalPaths){
        $rows+="$(Get-FileHash -LiteralPath $path | Select-Object -ExpandProperty Hash) $path"
    }
    foreach($key in 'HKCU:\Software\Classes\discord\shell\open\command','HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'){
        $item=Get-Item -LiteralPath $key -ErrorAction SilentlyContinue
        if($item){$rows+=@($item.GetValue(''),$item.GetValue('Discord'))}
    }
    $rows -join '|'
}
function Confirm-Stock {
    if((Get-DiscordState) -cne $before){throw 'Stock files, shortcuts, protocol or login changed'}
    if((Get-Content $prefs -Raw) -ne 'fixture'){throw 'Personal settings changed'}
    'Verified stock Discord and settings'
}
if($Launch -or $TestPC) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ClientProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr root, IntPtr after, string kind, string name);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, uint msg, IntPtr count, System.Text.StringBuilder text, uint flags, uint timeout, out IntPtr result);
    public static string LauncherMessage(IntPtr handle) {
        var text = new System.Text.StringBuilder(768);
        var child = IntPtr.Zero;
        while ((child = FindWindowEx(handle, child, "Static", null)) != IntPtr.Zero) {
            IntPtr count;
            SendMessageTimeout(child, 13, (IntPtr)text.Capacity, text, 2, 500, out count);
            if (count.ToInt64() > 0) return text.ToString();
        }
        return "";
    }
}
'@
}
function Confirm-Launch([string]$Name,[string]$Program,[string]$ClientFolder) {
    # A returning launcher alone tells us nothing about the client it started.
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $clientNames='Discord','DiscordDevelopment','DiscordCanary','DiscordPTB'
    function Get-TestClient {
        Get-Process -Name $clientNames -ErrorAction SilentlyContinue | Where-Object {
            if (!$_.Path) { return $false }
            $parent=Split-Path $_.Path
            $parent -eq $ClientFolder -or ($Name -eq 'Discord' -and $_.Name -eq 'Discord' -and
                (Split-Path $parent) -eq $stock -and (Split-Path $parent -Leaf) -match '^app-[0-9.]+$')
        }
    }
    try {
        if(!(Get-TestClient)) {
            if ($Name -eq 'Portable') {
                $shell=Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
                $worker=Start-Process -FilePath $shell -WindowStyle Hidden -PassThru -RedirectStandardOutput "$env:TEMP\portable.out" -RedirectStandardError "$env:TEMP\portable.err" -ArgumentList (
                    '-NoProfile -ExecutionPolicy Bypass -File "'+$Program+'" run'
                )
            } else { Start-Process -FilePath $Program -WindowStyle Hidden }
        }
        # Discord's splash may hand off to a different process after an update.
        # Require a full uninterrupted interval on the final window. Don't relaunch.
        $lastWindow=''
        $since=0
        while ($clock.Elapsed.TotalSeconds -lt 120) {
            Start-Sleep -Milliseconds 500
            if ($Name -eq 'Portable' -and $clock.Elapsed.TotalSeconds -gt 3) {
                foreach($app in Get-Process HaloCordPhoenix -ErrorAction Ignore) {
                    if ($app.MainWindowHandle -and $app.Path -eq "$portableDir\HaloCordPhoenix.exe") {
                        $message=[ClientProbe]::LauncherMessage($app.MainWindowHandle)
                        if ($message) {
                            [void]$app.CloseMainWindow()
                            throw "Portable launcher reported $message"
                        }
                    }
                }
            }
            $clients=@(Get-TestClient)
            $window=$clients | Where-Object {
                $bounds=New-Object ClientProbe+Rect
                $_.MainWindowHandle -and $_.Responding -and
                    [ClientProbe]::GetClientRect($_.MainWindowHandle,[ref]$bounds) -and
                    $bounds.Right -ge 600 -and $bounds.Bottom -ge 400 -and
                    $_.MainWindowTitle -notmatch 'error|failed|crash'
            } | Select-Object -First 1
            if (!$window) {
                if($lastWindow) { "$Name window went away ($($clients.Count) processes left)" }
                $lastWindow=''
                continue
            }
            $key="$($window.Id)/$($window.MainWindowHandle)"
            if ($key -ne $lastWindow) {
                $lastWindow=$key
                $since=$clock.ElapsedMilliseconds
                $size=New-Object ClientProbe+Rect
                [void][ClientProbe]::GetClientRect($window.MainWindowHandle,[ref]$size)
                "$Name $($window.FileVersion) $($size.Right)x$($size.Bottom) window found after $since ms"
            } elseif (($clock.ElapsedMilliseconds - $since) -ge 20000) {
                "$Name window responding after 20 seconds, working set $($window.WorkingSet64) bytes"
                return
            }
        }
        if($worker) {
            "Portable shell exited=$($worker.HasExited), code=$($worker.ExitCode)"
            Get-Process HaloCordPhoenix -ErrorAction Ignore | Select-Object ProcessName,MainWindowTitle,Responding | Out-Host
        }
        throw "$Name did not keep a responding window for 20 seconds ($($clients.Count) processes left)"
    } finally {
        # Disposable profile only. A tray client can remain after its last window closes.
        foreach($proc in Get-TestClient) { [void]$proc.CloseMainWindow() }
        Start-Sleep 3
        Get-TestClient | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep 2
        if ($worker) {
            Get-Content "$env:TEMP\portable.out","$env:TEMP\portable.err" -Tail 12 -ErrorAction Ignore
            if (!$worker.WaitForExit(10000)) {
                $worker.Kill()
                throw 'Portable command did not exit'
            }
            if ($worker.ExitCode) { throw "Portable command returned $($worker.ExitCode)" }
        }
    }
}
function Install-TestPortable {
    # Use the real payload just installed. Only GitHub's release metadata and
    # download are local fixtures, so nothing is published by the test.
    $payload=Join-Path $env:TEMP 'HaloCordPhoenix-Windows-x64.zip'
    Compress-Archive -LiteralPath "$folder\HaloCordPhoenix.exe","$folder\phoenix.dll","$folder\plugins.pack","$folder\version.txt" -DestinationPath $payload
    $digest=(Get-FileHash $payload).Hash.ToLowerInvariant()
    function Invoke-RestMethod {
        param($Uri,$TimeoutSec,$UserAgent)
        [pscustomobject]@{tag_name=$portableTag;draft=$false;prerelease=$true;published_at='2026-12-20'
            assets=@([pscustomobject]@{name='HaloCordPhoenix-Windows-x64.zip';digest="sha256:$digest";size=(Get-Item $payload).Length})}
    }
    function Invoke-WebRequest {
        param($Uri,[switch]$UseBasicParsing,$OutFile,$TimeoutSec)
        Copy-Item -LiteralPath $payload -Destination $OutFile
    }
    & $tool install developer
    if ((Get-FileHash "$portableDir\phoenix.dll").Hash -ne $hash) { throw 'Portable payload differs' }
}
$sig=Get-AuthenticodeSignature -FilePath $DiscordSetup
if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '^CN=Discord Inc\.,'){throw 'Discord publisher check failed'}
Invoke-Checked $DiscordSetup @('-s')
for($n=0;$n -lt 55 -and !(Test-Path "$stock\app-*\Discord.exe");$n++){Start-Sleep 1}
$exe=Get-ChildItem "$stock\app-*\Discord.exe"|Sort-Object LastWriteTime -Descending|Select-Object -First 1
if(!$exe){throw 'Regular Discord installation missing'}
$stockExe=$exe.FullName
"Regular Discord $($exe.VersionInfo.FileVersion)"
$places=@($start,[Environment]::GetFolderPath('Desktop'),[Environment]::GetFolderPath('CommonDesktopDirectory'),[Environment]::GetFolderPath('CommonPrograms'))
for($attempt=0;$attempt -lt 30;$attempt++){
    $stockLinks=@(Get-ChildItem -Path $places -Recurse -Filter Discord.lnk -ErrorAction SilentlyContinue|Select-Object -ExpandProperty FullName)
    if($stockLinks.Count){break}
    Start-Sleep 1
}
if(!$stockLinks.Count){
    if(!$TestPC){throw 'Discord did not create a shortcut'}
    'No shortcut from silent Discord install. Checking a separate stock shortcut fixture.'
    $stockLinks=@("$start\Stock control.lnk")
    $control=(New-Object -ComObject WScript.Shell).CreateShortcut($stockLinks[0])
    $control.TargetPath=$stockExe
    $control.Save()
}
$originalPaths=@($stockExe,"$stock\Update.exe")+$stockLinks
$prefs="$phoenix\halocord\userplugins\personal.txt"
[void][IO.Directory]::CreateDirectory((Split-Path $prefs))
[IO.File]::WriteAllText($prefs,'fixture')
$before=Get-DiscordState
Invoke-Checked $Setup @('--help')
Invoke-Checked $Setup @('--install','../bad') 2
Invoke-Checked $Setup @('--install','--quiet')
if(!(Test-Path "$phoenix\app\discord_media.exe")){throw 'No separate Phoenix install'}
Invoke-Checked "$folder\HaloCordPhoenix.exe" @('--check-discord')
Confirm-Stock
$keys=Get-ItemProperty $apps
if($keys.DisplayName -ne 'HaloCord' -or $keys.ModifyPath -ne ('"'+$setupCopy+'"') -or
   $keys.QuietUninstallString -ne ('"'+$setupCopy+'" --uninstall --quiet')){throw 'Incomplete Apps entry'}
$wsh=New-Object -ComObject WScript.Shell
if($wsh.CreateShortcut($shortcut).TargetPath -ne "$folder\HaloCordPhoenix.exe" -or
   $wsh.CreateShortcut($updates).TargetPath -ne $setupCopy){throw 'Bad Start menu targets'}
$loader="$folder\phoenix.dll"
$hash=(Get-FileHash $loader).Hash
$plugins="$folder\plugins.pack"
$pluginHash=(Get-FileHash $plugins).Hash
$version=Get-Content "$folder\version.txt" -Raw
# None of these desktop requests may reach GitHub or change the install.
# Exercise the shipped GUI executable through its unattended entry points.
$setupHash=(Get-FileHash $setupCopy).Hash
Invoke-Checked $setupCopy @('--desktop-update','stale-build') 1
Invoke-Checked $Setup @('--desktop-update',$version.Trim()) 1
Invoke-Checked $setupCopy @('--desktop-update',$version.Trim(),'missing-digest') 1
$previous=$env:HALOCORD_UPDATE_FROM
try {
    $env:HALOCORD_UPDATE_FROM='previous-build'
    Invoke-Checked $Setup @('--install','--quiet') 1
} finally {
    $env:HALOCORD_UPDATE_FROM=$previous
}
$lock=[IO.File]::Open("$env:LOCALAPPDATA\HaloCordPhoenix-Setup.lock",'OpenOrCreate','ReadWrite','None')
try {
    Invoke-Checked $Setup @('--install','--quiet') 1
} finally {
    $lock.Dispose()
}
if ((Get-FileHash $setupCopy).Hash -ne $setupHash -or (Get-FileHash $loader).Hash -ne $hash -or
    (Get-Content "$folder\version.txt" -Raw) -cne $version) { throw 'Rejected update changed installed files' }
Confirm-Stock
'Verified stale, incomplete, concurrent and wrong-location updates leave the installation intact'
[IO.File]::WriteAllText($loader,'damaged')
[IO.File]::WriteAllText("$folder\version.txt",'damaged')
[IO.File]::WriteAllText($plugins,'damaged')
Invoke-Checked $setupCopy @('--repair')
if((Get-FileHash $loader).Hash -ne $hash -or (Get-FileHash $plugins).Hash -ne $pluginHash -or
   (Get-Content "$folder\version.txt" -Raw) -ne $version){throw 'Repair failed'}
Confirm-Stock
$personal="$folder\personal.txt"
[IO.File]::WriteAllText($personal,'keep')
# Reproduce the old redirect in a separate shortcut. Keep the real Discord
# links under the same byte-for-byte checks throughout.
$legacyPath="$start\Discord recovery fixture.lnk"
if(Test-Path $legacyPath){throw 'Unexpected pre-existing shortcut'}
$legacyLink=$wsh.CreateShortcut($legacyPath)
$legacyLink.TargetPath="$folder\HaloCordPhoenix.exe"
$legacyLink.IconLocation="$stockExe,0"
$legacyLink.Arguments='--start-minimized'
$legacyLink.Save()
Invoke-Checked $setupCopy @('--uninstall','--quiet')
Start-Sleep 5
$restored=$wsh.CreateShortcut($legacyPath)
if($restored.TargetPath -ne $stockExe -or $restored.Arguments -ne '--start-minimized'){
    throw 'Uninstall did not restore the redirected shortcut and arguments'
}
'Verified recovery of the redirected Discord shortcut'
foreach($entry in $loader,$plugins,$setupCopy,$apps,$shortcut,$updates){
    if(Test-Path $entry){throw "Uninstall left $entry behind"}
}
if((Get-Content $personal -Raw) -ne 'keep'){throw 'Uninstall deleted personal data'}
Confirm-Stock
if ($PreviousSetup) {
    # Uninstall deliberately preserves Phoenix. Use a clean app folder for
    # the older installer so we test a forward upgrade, never a downgrade.
    # This root was absent at the start of this disposable run.
    $candidateApp = Get-Item -LiteralPath "$phoenix\app" -Force
    if ($candidateApp.FullName -ine [IO.Path]::GetFullPath("$phoenix\app") -or
        !$candidateApp.PSIsContainer -or ($candidateApp.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Test-Path -LiteralPath "$phoenix\candidate-app")) {
        throw 'Unexpected test install directory'
    }
    Rename-Item -LiteralPath $candidateApp.FullName -NewName 'candidate-app' -ErrorAction Stop
    Confirm-Stock
    Invoke-Checked $PreviousSetup @('--install','--quiet')
    Invoke-Checked "$folder\HaloCordPhoenix.exe" @('--check-discord')
    Confirm-Stock
    $oldVersion=(Get-Content "$folder\version.txt" -Raw).Trim()
    if (!$oldVersion -or $oldVersion -eq $version.Trim()) { throw 'Need two different installed builds' }
    $payload=@($loader,"$folder\HaloCordPhoenix.exe",$setupCopy,"$folder\version.txt")
    $prior=(Get-FileHash -LiteralPath $payload).Hash -join ','
    $previous=$env:HALOCORD_UPDATE_FROM
    try {
        $env:HALOCORD_UPDATE_FROM=$oldVersion
        # Hold the third file open. The first two replacements must roll back.
        $busy=[IO.File]::Open($setupCopy,'Open','Read','Read')
        try {
            Invoke-Checked $Setup @('--install','--quiet') 1
        } finally {
            $busy.Dispose()
        }
        if (((Get-FileHash -LiteralPath $payload).Hash -join ',') -ne $prior) { throw 'Partial update survived rollback' }
        Confirm-Stock
        Invoke-Checked $Setup @('--install','--quiet')
    } finally {
        $env:HALOCORD_UPDATE_FROM=$previous
    }
    if ((Get-FileHash $setupCopy).Hash -ne $setupHash -or (Get-FileHash $loader).Hash -ne $hash -or
        (Get-Content "$folder\version.txt" -Raw) -cne $version -or (Get-Content $personal -Raw) -ne 'keep') {
        throw 'Retry did not recover the candidate build and preserve personal files'
    }
    "Verified interrupted update, rollback and retry from $oldVersion to $($version.Trim())"
} else {
    Invoke-Checked $Setup @('--install','--quiet')
}
Confirm-Stock
if ($Launch) {
    $tool=Join-Path $PSScriptRoot 'HaloCord.ps1'
    $portableTag='developer-333333333333'
    $portableDir="$env:LOCALAPPDATA\HaloCordBuilds\$portableTag"
    Install-TestPortable
    $broken=Join-Path (Split-Path $prefs) 'broken-plugin.wasm'
    [IO.File]::WriteAllText($broken,'incomplete plugin')
    $report=(& $tool doctor) -join ' '
    if ($report -notmatch 'Regular Discord found' -or $report -notmatch 'Phoenix found in its separate folder' -or
        $report -notmatch "Portable build $portableTag selected" -or $report.Contains($env:USERPROFILE)) {
        throw 'Unexpected report on a fresh install'
    }
    $report
}
if($Launch -or $TestPC) { Confirm-Launch 'HaloCord' "$folder\HaloCordPhoenix.exe" "$phoenix\app" }
if ($Launch) {
    $staging="$folder\discord"
    if (Get-ChildItem -LiteralPath $staging -Directory -ErrorAction Ignore | Where-Object Name -Match '^\d+\.'){
        throw 'A clean launch downloaded a different version of Discord'
    }
    # Simulate a pending update left behind by a newer build. The installed
    # app must stay usable without replacing either copy or asking a question.
    $future="$staging\99.0.0.0"
    [void][IO.Directory]::CreateDirectory($future)
    [IO.File]::WriteAllText("$future\fixture.txt",'untouched')
    $client=Get-ChildItem "$phoenix\app\Discord*.exe" -File | Where-Object Name -Match '^Discord(Development|Canary|PTB)?\.exe$' | Select-Object -First 1
    $beforeRestart=(Get-FileHash -LiteralPath $client.FullName).Hash
    Confirm-Launch 'HaloCord restart' "$folder\HaloCordPhoenix.exe" "$phoenix\app"
    if ((Get-FileHash -LiteralPath $client.FullName).Hash -ne $beforeRestart -or
        (Get-Content "$future\fixture.txt" -Raw) -ne 'untouched') { throw 'Incompatible update changed files' }
}
Invoke-Checked $Setup @('--remove')
if((Test-Path $loader) -or (Test-Path $apps)){throw 'Removal failed'}
Confirm-Stock
# A chosen folder: move an install there, launch, repair, remove, go back.
$picked="$env:SystemDrive\HaloCord picked folder"
$custom="$picked\HaloCordPhoenix"
$choice="$env:LOCALAPPDATA\HaloCordPhoenix.folder"
$busy="$env:SystemDrive\HaloCord busy folder"
if((Test-Path $picked) -or (Test-Path $busy) -or (Test-Path $choice)){throw 'This machine is not clean for folder tests'}
function Confirm-Home([string]$At) {
    if((Get-FileHash "$At\phoenix.dll").Hash -ne $hash){throw "Wrong loader in $At"}
    if($wsh.CreateShortcut($shortcut).TargetPath -ne "$At\HaloCordPhoenix.exe" -or
       $wsh.CreateShortcut($updates).TargetPath -ne "$At\HaloCordPhoenix-Setup.exe"){throw "Start menu does not point at $At"}
    if((Get-ItemProperty $apps).ModifyPath -ne ('"'+"$At\HaloCordPhoenix-Setup.exe"+'"')){throw "Apps entry does not point at $At"}
    if((Get-Content "$At\personal.txt" -Raw) -ne 'keep'){throw "Personal file did not follow to $At"}
}
Invoke-Checked $Setup @('--install','--quiet')
Invoke-Checked $Setup @('--install','--quiet','--dir',"`"$picked`"")
Confirm-Home $custom
if(Test-Path "$folder\HaloCordPhoenix.exe"){throw 'Move left the old launcher behind'}
if((Get-Content $choice -Raw).Trim() -ne $custom){throw 'Chosen folder was not remembered'}
Confirm-Stock
if($Launch -or $TestPC) { Confirm-Launch 'HaloCord' "$custom\HaloCordPhoenix.exe" "$phoenix\app" }
[IO.File]::WriteAllText("$custom\phoenix.dll",'damaged')
Invoke-Checked "$custom\HaloCordPhoenix-Setup.exe" @('--repair')
Confirm-Home $custom
[void][IO.Directory]::CreateDirectory("$busy\HaloCordPhoenix")
[IO.File]::WriteAllText("$busy\HaloCordPhoenix\other.txt",'not ours')
Invoke-Checked $Setup @('--install','--quiet','--dir',"`"$busy`"") 1
Confirm-Home $custom
if(@(Get-ChildItem "$busy\HaloCordPhoenix").Count -ne 1){throw 'A refused folder was changed'}
Invoke-Checked "$custom\HaloCordPhoenix-Setup.exe" @('--uninstall','--quiet')
Start-Sleep 5
if((Test-Path "$custom\phoenix.dll") -or (Test-Path $apps) -or (Test-Path $shortcut)){throw 'Removal from the chosen folder failed'}
if((Get-Content "$custom\personal.txt" -Raw) -ne 'keep'){throw 'Removal deleted personal data'}
Invoke-Checked $Setup @('--install','--quiet')
Confirm-Home $custom
Invoke-Checked $Setup @('--install','--quiet','--dir',"`"$env:LOCALAPPDATA`"")
Confirm-Home $folder
if((Test-Path $choice) -or (Test-Path "$custom\HaloCordPhoenix.exe")){throw 'Moving back to the default folder was incomplete'}
Invoke-Checked $Setup @('--remove')
if((Test-Path $loader) -or (Test-Path $apps)){throw 'Removal failed after moving back'}
Confirm-Stock
'Verified chosen folder: move, launch, repair, refusal, removal, reinstall and move back'
'Lifecycle checks passed'
if($Launch) {
    Invoke-Checked "$portableDir\HaloCordPhoenix.exe" @('--check-discord')
    Confirm-Launch 'Portable' $tool "$phoenix\app"
    if ((Get-Content "$future\fixture.txt" -Raw) -ne 'untouched') { throw 'Portable launch changed a pending update' }
    if ((Test-Path $loader) -or (Test-Path $apps) -or (Test-Path $shortcut)) { throw 'Portable launch reinstalled HaloCord' }
    & $tool remove $portableTag
    if ((Test-Path $portableDir) -or !(Test-Path $broken)) { throw 'Unexpected portable removal' }
    Confirm-Stock
    Confirm-Launch 'Discord' $stockExe $exe.DirectoryName
}
