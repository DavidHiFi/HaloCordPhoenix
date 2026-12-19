#Requires -Version 5.1
# Disposable Windows machines only. Installs signed Discord and exercises
# HaloCord Setup without a Discord account. No user interaction is needed.
param([Parameter(Mandatory)][string]$Setup,[Parameter(Mandatory)][string]$DiscordSetup,
      [switch]$TestPC)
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
$sig=Get-AuthenticodeSignature -FilePath $DiscordSetup
if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '^CN=Discord Inc\.,'){throw 'Discord publisher check failed'}
Invoke-Checked $DiscordSetup @('-s')
for($n=0;$n -lt 55 -and !(Test-Path "$stock\app-*\Discord.exe");$n++){Start-Sleep 1}
$exe=Get-ChildItem "$stock\app-*\Discord.exe"|Sort-Object LastWriteTime -Descending|Select-Object -First 1
if(!$exe){throw 'Regular Discord installation missing'}
$stockExe=$exe.FullName
"Regular Discord $($exe.VersionInfo.FileVersion)"
$stockLinks=@(Get-ChildItem -Path $start,([Environment]::GetFolderPath('Desktop')) -Recurse -Filter Discord.lnk -ErrorAction SilentlyContinue|Select-Object -ExpandProperty FullName)
if(!$stockLinks.Count){throw 'Discord did not create a shortcut'}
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
$version=Get-Content "$folder\version.txt" -Raw
[IO.File]::WriteAllText($loader,'damaged')
[IO.File]::WriteAllText("$folder\version.txt",'damaged')
Invoke-Checked $setupCopy @('--repair')
if((Get-FileHash $loader).Hash -ne $hash -or (Get-Content "$folder\version.txt" -Raw) -ne $version){throw 'Repair failed'}
Confirm-Stock
$personal="$folder\personal.txt"
[IO.File]::WriteAllText($personal,'keep')
Invoke-Checked $setupCopy @('--uninstall','--quiet')
Start-Sleep 5
foreach($entry in $loader,$setupCopy,$apps,$shortcut,$updates){
    if(Test-Path $entry){throw "Uninstall left $entry behind"}
}
if((Get-Content $personal -Raw) -ne 'keep'){throw 'Uninstall deleted personal data'}
Confirm-Stock
Invoke-Checked $Setup @('--install','--quiet')
Confirm-Stock
Invoke-Checked $Setup @('--remove')
if((Test-Path $loader) -or (Test-Path $apps)){throw 'Removal failed'}
Confirm-Stock
'Lifecycle checks passed'
