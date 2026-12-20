#Requires -Version 5.1
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2
. (Join-Path $PSScriptRoot 'paint-probe.ps1')
. (Join-Path $PSScriptRoot 'window-probe.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'PaintPixels.cs')

$script:assertions = 0
function Assert-Equal($Expected, $Actual, [string]$Case) {
    if ($Expected -ne $Actual) { throw "$Case expected '$Expected', received '$Actual'." }
    $script:assertions++
}

foreach ($caption in @('Build expired', 'This build has expired. Please update to the latest version. (Built 2026-12-06.)',
                  'Your version of Discord has expired.', "This build has expired.`r`nPlease update Discord.")) {
    Assert-Equal 'Expired' (Resolve-HcWindowNotice (10 + (Get-HcNoticeFlags $caption))) 'expired heading'
}
$version = '2.0.101652'
Assert-Equal 'ObservedHealthy' (Resolve-HcWindowCheck 'Responsive' 'SignedOut') 'only ready sign-in passes'
Assert-Equal 'Failed' (Resolve-HcWindowCheck 'Failed' 'SignedOut') 'a form alone cannot pass'
Assert-Equal 'Inconclusive' (Resolve-HcWindowCheck 'Inconclusive' 'SignedOut') 'brief form'
foreach ($category in 'Expired','PatchError','GraphicsError','NetworkError','Verification','UnsupportedBuild','Dialog','ErrorScreen') {
    Assert-Equal 'Blocked' (Resolve-HcWindowCheck 'Responsive' $category) "responsive $category"
}
foreach ($category in 'SignedOutExpiring','SignedOutUpdate','SignedOutExpiringUpdate') {
    Assert-Equal 'UpdateRequired' (Resolve-HcWindowCheck 'Responsive' $category) "form with $category"
}
foreach ($category in 'TimedOut','Loading','Unavailable','UnknownScreen','UnknownScreenExpiring','BrowserPending','NotSampled','') {
    Assert-Equal 'Inconclusive' (Resolve-HcWindowCheck 'Responsive' $category) "unknown status $category"
}
$package = @{version=$version;sha256='a' * 64;url="https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/$version/full.distro"}
$pin = @{desktop=@{windows=$version};distros=@{'windows-x86_64'=$package}}
Assert-Equal $version (Get-HcStablePin $pin) 'expected Stable build'
foreach ($field in 'version','sha256','url') {
    $before = $package[$field]
    $package[$field] = 'wrong'
    $rejected = $false
    try { $null = Get-HcStablePin $pin } catch { $rejected = $true }
    Assert-Equal $true $rejected "invalid candidate $field"
    $package[$field] = $before
}
$details = Get-HcNoticeFlags 'This build expires in 6 days. Please update to the latest version.'
$action = Get-HcNoticeFlags 'Log In'
$identity = Get-HcNoticeFlags 'Email or phone number'
$password = Get-HcNoticeFlags 'Password *'
$labels = $action -bor $identity -bor $password
$submit = Get-HcFormControlFlags $action 'ControlType.Button' $true $false
$inputEmail = Get-HcFormControlFlags $identity 'ControlType.Edit' $true $false
$inputPassword = Get-HcFormControlFlags 0 'ControlType.Edit' $true $true
$controls = $submit -bor $inputEmail -bor $inputPassword
$login = $controls -bor 32768
Assert-Equal 28672 $controls 'all required controls'
Assert-Equal 0 (Get-HcFormControlFlags $action 'ControlType.Button' $false $false) 'disabled button'
Assert-Equal 0 (Get-HcFormControlFlags $password 'ControlType.Edit' $true $false) 'unprotected password'
Assert-Equal 0 (Get-HcFormControlFlags $identity 'ControlType.Text' $true $false) 'input label alone'
Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice (10 + $labels)) 'static labels'
Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice (10 + $controls)) 'controls from different windows'
Assert-Equal 'Dialog' (Resolve-HcWindowNotice (10 + ($login -bor 65536))) 'modal over form'
Assert-Equal 'Dialog' (Resolve-HcWindowNotice (10 + 65536)) 'dialog alone'
Assert-Equal 'BrowserPending' (Resolve-HcWindowNotice (10 + (Get-HcNoticeFlags 'Check your browser'))) 'browser handoff'
Assert-Equal 'ErrorScreen' (Resolve-HcWindowNotice (10 + (Get-HcNoticeFlags 'HaloCord - Patch Error'))) 'patch error dialog'
foreach ($case in @(
    @('HaloCord Phoenix - Patch Error','PatchError'), @('Unsupported graphics driver','GraphicsError'),
    @('No internet connection','NetworkError'), @('Verify your account','Verification'),
    @('This version is no longer supported.','UnsupportedBuild')
)) {
    $blocked = $login -bor $details -bor (Get-HcNoticeFlags $case[0])
    Assert-Equal $case[1] (Resolve-HcWindowNotice (10 + $blocked)) "blocker over login $($case[1])"
    Assert-Equal 'Expired' (Resolve-HcWindowNotice (11 + $blocked)) "expiry above $($case[1])"
}
Assert-Equal 'Unavailable' (Resolve-HcWindowNotice 536870922) 'unrecognised status bit'
Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice (10 + 131072)) 'no recognised controls'
foreach ($partial in @($action, $identity, $password, ($action -bor $password), ($action -bor $identity), ($password -bor $identity), (Get-HcNoticeFlags 'Welcome back!'))) {
    Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice (10 + $partial)) 'a partial form is not a login'
}
Assert-Equal 'SignedOut' (Resolve-HcWindowNotice (10 + $login)) 'complete sign-in form'
Assert-Equal 'Loading' (Resolve-HcWindowNotice (10 + ($login -bor (Get-HcNoticeFlags 'Loading...')))) 'loading can cover a login form'
Assert-Equal 'ErrorScreen' (Resolve-HcWindowNotice (10 + ($login -bor (Get-HcNoticeFlags 'Retry')))) 'retry can cover a login form'
Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice (10 + ($action -bor (Get-HcNoticeFlags 'Register')))) 'landing page is not a complete form'
Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice (10 + ($inputEmail -bor $inputPassword -bor (Get-HcNoticeFlags 'Forgot your password?')))) 'recovery action is not submit'
Assert-Equal 'SignedOutExpiring' (Resolve-HcWindowNotice (10 + ($details -bor $login))) 'advance warning is observable'
Assert-Equal 'UnknownScreenExpiring' (Resolve-HcWindowNotice (10 + $details)) 'notice alone is not readiness'
Assert-Equal 'Expired' (Resolve-HcWindowNotice (10 + ($details -bor $login -bor 1 -bor 4))) 'blocked beats ready or partial'
Assert-Equal 'Inconclusive' (Resolve-HcWindowNotice (10 + ($login -bor 4))) 'partial tree'
Assert-Equal 'SignedOutUpdate' (Resolve-HcWindowNotice (10 + ($login -bor 2))) 'update banner'
Assert-Equal 'UnknownScreen' (Resolve-HcWindowNotice 10) 'splash screen'
Assert-Equal 'Unavailable' (Resolve-HcWindowNotice 0) 'worker exited early'
Assert-Equal 0 (Get-HcNoticeFlags 'Check the log in your documents') 'loose match'
Assert-Equal 0 (Get-HcNoticeFlags ('x' * 600)) 'unbounded label'
Assert-Equal 128 (Get-HcNoticeFlags 'Welcome back!') 'login heading'
Assert-Equal 'Inconclusive' (Get-HcWindowNotice -Window ([IntPtr]::Zero) -ClientId 0) 'bounded worker with no client'

function Get-SyntheticStats(
    [string]$State = 'Read', [int]$Untouched = 0, [int]$Contrast = 0,
    [int]$Outside = 0, [int]$Tiles = 0, [int]$OuterTiles = 0
) {
    [pscustomobject]@{
        State = $State; Untouched = $Untouched; Contrast = $Contrast
        OutsideCenter = $Outside; ActiveTiles = $Tiles; OuterTiles = $OuterTiles
    }
}

Assert-Equal 'Blank' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 5)) 'Nearly uniform'
Assert-Equal 'CaptureUnavailable' (Get-HcPaintFrameKind (Get-SyntheticStats -Untouched 80)) 'Incomplete capture'
Assert-Equal 'Blank' (Get-HcPaintFrameKind (Get-SyntheticStats -Untouched 79)) 'Sentinel threshold boundary'
Assert-Equal 'WindowUnavailable' (Get-HcPaintFrameKind (Get-SyntheticStats -State 'WindowUnavailable')) 'Window hidden or geometry unsuitable'
Assert-Equal 'TargetChanged' (Get-HcPaintFrameKind (Get-SyntheticStats -State 'TargetChanged')) 'Native owner check failed'
Assert-Equal 'Unclassified' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 8)) 'Scattered low contrast evidence'
Assert-Equal 'CentralSparse' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 22 -Tiles 1)) 'Centred spinner'
Assert-Equal 'CentralSparse' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 256 -Outside 5 -Tiles 6)) 'Sparse content boundary'
Assert-Equal 'Unclassified' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 256 -Outside 6 -Tiles 6)) 'Spread outside sparse boundary'
Assert-Equal 'Unclassified' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 500 -Tiles 4)) 'Large central shape'
Assert-Equal 'Unclassified' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 500 -Outside 400)) 'Background gradient'
Assert-Equal 'Unclassified' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 500 -Outside 400 -Tiles 4 -OuterTiles 1)) 'One exterior tile'
Assert-Equal 'Structured' (Get-HcPaintFrameKind (Get-SyntheticStats -Contrast 105 -Outside 65 -Tiles 4 -OuterTiles 2)) 'Paint evidence boundary'

$blankSeries = @('Blank') * 5
$loadingSeries = @('CentralSparse') * 5
Assert-Equal 'BlankSuspected' (Get-HcPaintOutcome $blankSeries 12000) 'Persistent blank'
Assert-Equal 'LoadingSuspected' (Get-HcPaintOutcome $loadingSeries 12000) 'Persistent centred activity'
Assert-Equal 'Unclassified' (Get-HcPaintOutcome $blankSeries 11999) 'Blank sampling span too short'
Assert-Equal 'Unclassified' (Get-HcPaintOutcome $loadingSeries 11999) 'Loading sampling span too short'
Assert-Equal 'PaintObserved' (Get-HcPaintOutcome (@('Structured') * 5) 12000) 'Static rendered content'
Assert-Equal 'PaintObserved' (Get-HcPaintOutcome @('Blank','CentralSparse','CentralSparse','Structured','Structured') 13000) 'Startup recovered'
Assert-Equal 'PaintObserved' (Get-HcPaintOutcome @('CaptureUnavailable','WindowUnavailable','Blank','Structured','Structured') 13000) 'Early capture unavailable then recovered'
Assert-Equal 'Unclassified' (Get-HcPaintOutcome @('Structured','Structured','Structured','Blank','Structured') 13000) 'Last frame alone cannot pass'
Assert-Equal 'Unclassified' (Get-HcPaintOutcome @('Blank','Blank','CentralSparse','Blank','Blank') 13000) 'Mixed blank and loading evidence'
Assert-Equal 'CaptureUnavailable' (Get-HcPaintOutcome @('Blank','Blank','CaptureUnavailable','Blank','Blank') 13000) 'Partial capture blocks blank verdict'
Assert-Equal 'WindowUnavailable' (Get-HcPaintOutcome @('CentralSparse','CentralSparse','CentralSparse','CentralSparse','WindowUnavailable') 13000) 'Unavailable window blocks loading verdict'
Assert-Equal 'TargetChanged' (Get-HcPaintOutcome @('Blank','Blank','TargetChanged','Structured','Structured') 13000) 'Identity failure blocks success'

foreach ($case in @(
    @{ Code = 0; Kind = 'PaintObserved' }, @{ Code = 20; Kind = 'BlankSuspected' },
    @{ Code = 21; Kind = 'LoadingSuspected' }, @{ Code = 22; Kind = 'CaptureUnavailable' },
    @{ Code = 23; Kind = 'WindowUnavailable' }, @{ Code = 24; Kind = 'Unclassified' },
    @{ Code = 25; Kind = 'TargetChanged' }, @{ Code = 26; Kind = 'WorkerUnavailable' },
    @{ Code = 1; Kind = 'WorkerUnavailable' }
)) {
    Assert-Equal $case.Kind (Get-HcPaintWorkerOutcome $case.Code) 'Worker result mapping'
}

$flat = [Func[int,int,int]]{ param($x, $y) return 0xfffeff }
$black = [Func[int,int,int]]{ param($x, $y) return 0x000000 }
$untouched = [Func[int,int,int]]{
    param($x, $y)
    if ($y -eq 0 -and $x -lt 80) { return [HaloCord.Smoke.PaintPixels]::Sentinel($x, $y) }
    return 0x111113
}
$spinner = [Func[int,int,int]]{
    param($x, $y)
    if (($x -ge 77 -and $x -lt 83) -and ($y -ge 48 -and $y -lt 52)) { return 0xf1f1f1 }
    return 0x313238
}
$spinnerLater = [Func[int,int,int]]{
    param($x, $y)
    if (($x -ge 79 -and $x -lt 86) -and ($y -ge 48 -and $y -lt 52)) { return 0xf1f1f1 }
    return 0x313238
}
$gradient = [Func[int,int,int]]{
    param($x, $y)
    return [int]($x * 0x010101)
}
$form = [Func[int,int,int]]{
    param($x, $y)
    if ($x -ge 35 -and $x -lt 125 -and $y -ge 16 -and $y -lt 84) {
        if (($y % 12) -lt 4) { return 0xc8c8cf }
        return 0x303140
    }
    return 0x191a20
}

Assert-Equal 'Blank' (Get-HcPaintFrameKind ([HaloCord.Smoke.PaintPixels]::Measure($flat))) 'Bright flat pixel source'
Assert-Equal 'Blank' (Get-HcPaintFrameKind ([HaloCord.Smoke.PaintPixels]::Measure($black))) 'Black pixel source'
$partialStats = [HaloCord.Smoke.PaintPixels]::Measure($untouched)
Assert-Equal 80 $partialStats.Untouched 'Measure exactly the seeded pixels left intact'
Assert-Equal 'CaptureUnavailable' (Get-HcPaintFrameKind $partialStats) 'Intact sentinel signal'
Assert-Equal 'CentralSparse' (Get-HcPaintFrameKind ([HaloCord.Smoke.PaintPixels]::Measure($spinner))) 'Sparse centre pixels'
Assert-Equal 'CentralSparse' (Get-HcPaintFrameKind ([HaloCord.Smoke.PaintPixels]::Measure($spinnerLater))) 'Moved centre pixels still read as loading-like'
Assert-Equal 'Unclassified' (Get-HcPaintFrameKind ([HaloCord.Smoke.PaintPixels]::Measure($gradient))) 'Smooth gradient lacks edges'
Assert-Equal 'Structured' (Get-HcPaintFrameKind ([HaloCord.Smoke.PaintPixels]::Measure($form))) 'Form-shaped pixel distribution'

try {
    $dummyClients = @([Diagnostics.Process]::new(), [Diagnostics.Process]::new())
    try {
        Invoke-HcPaintProbe -Stage first-open -Clients $dummyClients -Windows @([IntPtr]1, [IntPtr]2) -Images @('one','two') -Loaders @('one','two') -FixtureStartedUtc ([DateTime]::UtcNow)
        throw 'Expected the opt-in gate to throw.'
    } finally {
        $dummyClients | ForEach-Object { $_.Dispose() }
    }
} catch {
    Assert-Equal 'The paint probe requires an explicitly selected fresh signed-out fixture on hosted Windows CI.' $_.Exception.Message 'Missing opt-in rejects before target inspection'
}

"$script:assertions paint checks passed on Windows PowerShell $($PSVersionTable.PSVersion). No native capture was called."
