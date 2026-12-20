#Requires -Version 5.1
# Dot-source only from the disposable smoke test. Importing does not sample anything.

function Get-HcStablePin($Pin) {
    $package = $Pin.distros.'windows-x86_64'
    $version = $Pin.desktop.windows
    if ($version -isnot [string] -or $version -cnotmatch '^2\.0\.[0-9]+$' -or
        $package.version -cne $version -or $package.sha256 -cnotmatch '^[a-f0-9]{64}$' -or
        $package.url -cne "https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/$version/full.distro") {
        throw 'The selected installer was not built for a pinned Stable Phoenix package.'
    }
    return $version
}

function Assert-HcStableImage([string]$Path, [string]$Version) {
    $entry = Get-Item -LiteralPath $Path -ErrorAction Stop
    $packaging = Join-Path $entry.DirectoryName 'discord-packaging.json'
    $manifest = Get-Content -LiteralPath $packaging -Encoding utf8 -Raw | ConvertFrom-Json
    if ($entry.Name -cne 'Discord.exe' -or $entry.VersionInfo.ProductVersion -cne $Version -or
        $manifest.channel -cne 'stable' -or $manifest.runtime_executable -cne $entry.Name) {
        throw 'The running package differs from the Stable build selected for this test.'
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $entry.FullName
    if ($signature.Status -ne 'Valid' -or
        $signature.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false) -cne 'Discord Inc.') {
        throw 'The executable did not pass the Discord publisher check.'
    }
    Write-Host "Verified Discord Stable $Version and its publisher."
}

function Get-HcWindowSample {
    param([Diagnostics.Process]$Client, [string]$Image, [string]$Loader)

    $sample = [ordered]@{
        Identity = 'Unknown'
        Geometry = 'Unknown'
        Health = 'Unknown'
        Window = [IntPtr]::Zero
        PrivateBytes = $null
        Frame = $null
    }
    try {
        $Client.Refresh()
        if ($Client.HasExited) {
            $sample.Identity = 'Exited'
            return [pscustomobject]$sample
        }
        $module = $Client.MainModule
        if ($null -eq $module) { return [pscustomobject]$sample }
        if ($module.FileName -ine $Image) {
            $sample.Identity = 'ImageMismatch'
            return [pscustomobject]$sample
        }

        $modules = $Client.Modules
        if ($modules.Count -eq 0) { return [pscustomobject]$sample }
        $found = $false
        foreach ($loaded in $modules) {
            if ($loaded.FileName -ieq $Loader) {
                $found = $true
                break
            }
        }
        if (!$found) {
            $sample.Identity = 'LoaderMismatch'
            return [pscustomobject]$sample
        }

        $sample.Identity = 'Matched'
        $sample.PrivateBytes = $Client.PrivateMemorySize64
        $sample.Window = $Client.MainWindowHandle
        $sample.Frame = [HaloCord.Smoke.WindowProbe]::Read($sample.Window, $Client.Id)
        $sample.Geometry = $sample.Frame.Geometry
        $sample.Health = $sample.Frame.Health
    } catch {
        # A process/module/handle race is unknown. Do not print the exception.
    }
    return [pscustomobject]$sample
}

# Only fixed roles leave the worker. Never log element names, inputs or login links.
function Get-HcNoticeFlags([string]$Name) {
    if (!$Name -or $Name.Length -gt 512) { return 0 }
    $Name = ($Name -replace '\s+', ' ').Trim()
    if ($Name -match '^(?:(?:This |Your )?(?:build|version)(?: of Discord)? (?:has )?expired)[.!]?(?: Please update(?: Discord)?(?: to the latest version)?[.!]?)?(?: ?\(Built \d{4}-\d{2}-\d{2}\.?\))?$') { return 1 }
    if ($Name -match '^Discord update for HaloCord Phoenix(?:\s+\S+)?$|^Discord \d[\d.]* is ready to download \(|^Restart Discord to install it(?: with the HaloCord Phoenix update)?[.!]') { return 2 }
    if ($Name -match '^(?:This |Your )?(?:build|version)(?: of Discord)? expires (?:in \d+ (?:minutes?|hours?|days?|weeks?)|soon)[.!]?(?: Please update(?: Discord)?(?: to the latest version)?[.!]?)?(?: ?\(Built \d{4}-\d{2}-\d{2}\.?\))?$') { return 8 }
    if ($Name -match '^(?:Log in to Discord|Log in|Sign in|Login)$') { return 16 }
    if ($Name -match '^(?:Email(?: address)? or phone(?: number)?|Phone number or email|Email(?: address)?)(?: ?\*)?$') { return 32 }
    if ($Name -match '^Password(?: ?\*)?$') { return 64 }
    if ($Name -match '^(?:Log in with (?:a )?QR code|Forgot your password\?|Welcome back!?)$') { return 128 }
    if ($Name -match '^(?:Register|Create (?:an? )?account|Sign up|Need an account\?)$') { return 256 }
    if ($Name -match '^(?:Log in (?:with|using) (?:a |your )?passkey|Use (?:a |your )?passkey)$') { return 512 }
    if ($Name -match '^(?:Connecting|Starting|Loading|Downloading update|Checking for updates|Updating)(?:\.{1,3}|…)?$') { return 1024 }
    if ($Name -match '^(?:Retry|Try again|Connection failed|Something went wrong|Update required|Check your connection)[.!]?$') { return 2048 }
    if ($Name -match '^HaloCord Phoenix - Patch Error$') { return 16777216 }
    if ($Name -match '^(?:Discord|HaloCord(?: Phoenix)?|Sunbird)? ?-? ?(?:Patch Error|Fatal Error|Application Error|Crash Report|An error occurred|Unexpected error|Discord has crashed)[.!]?$') { return 2048 }
    if ($Name -match '^(?:Failed to (?:initialise|initialize) (?:GPU|graphics|DirectX)|Hardware acceleration (?:is )?(?:unavailable|required)|Unsupported graphics (?:driver|device))[.!]?$') { return 33554432 }
    if ($Name -match '^(?:Unable to connect(?: to Discord)?|No internet connection|Network error|Connection timed out|You are offline)[.!]?$') { return 67108864 }
    if ($Name -match '^(?:Verify (?:your )?(?:account|email|phone number)|Verification required|Confirm your identity)[.!]?$') { return 134217728 }
    if ($Name -match '^(?:Unsupported version|This version is no longer supported|Your version of Discord is out of date)[.!]?$') { return 268435456 }
    if ($Name -match '^(?:OK|Close|Quit|Exit|Cancel|Dismiss)$') { return 4194304 }
    if ($Name -match '^(?:Check your browser|Continue in browser|Open browser|Launch browser|Waiting for login)[.!…]*$') { return 8388608 }
    if ($Name -match '^(?:Check for updates|Download update|Install update|Update now|Update Discord|Restart to update)[.!…]*$') { return 2 }
    return 0
}

function Get-HcFormControlFlags([int]$Label, [string]$Role, [bool]$Enabled, [bool]$Protected) {
    if (!$Enabled) { return 0 }
    if ($Role -eq 'ControlType.Button' -and ($Label -band 16)) { return 4096 }
    if ($Role -ne 'ControlType.Edit') { return 0 }
    if ($Protected) { return 16384 }
    if ($Label -band 32) { return 8192 }
    return 0
}

function Resolve-HcWindowNotice([int]$Code) {
    if ($Code -lt 10 -or $Code -gt 536870921) { return 'Unavailable' }
    $bits = $Code - 10
    if ($bits -band 1) { return 'Expired' }
    if ($bits -band 16777216) { return 'PatchError' }
    if ($bits -band 33554432) { return 'GraphicsError' }
    if ($bits -band 67108864) { return 'NetworkError' }
    if ($bits -band 134217728) { return 'Verification' }
    if ($bits -band 268435456) { return 'UnsupportedBuild' }
    if ($bits -band 65536) { return 'Dialog' }
    if ($bits -band 4) { return 'Inconclusive' }
    if ($bits -band 2048) { return 'ErrorScreen' }
    if ($bits -band 1024) { return 'Loading' }
    if ($bits -band 8388608) { return 'BrowserPending' }
    # Require all three enabled controls in one window or UIA document.
    $form = ($bits -band 61440) -eq 61440
    $result = if ($form) { 'SignedOut' } else { 'UnknownScreen' }
    if ($bits -band 8) { $result += 'Expiring' }
    if ($bits -band 2) { $result += 'Update' }
    return $result
}

function Resolve-HcWindowCheck([string]$WindowState, [string]$Notice) {
    # A responsive patch error or update prompt is not a usable client.
    if ($WindowState -eq 'Failed') { return 'Failed' }
    if ($Notice -in 'Expired','PatchError','GraphicsError','NetworkError','Verification','UnsupportedBuild','Dialog','ErrorScreen') {
        return 'Blocked'
    }
    if ($WindowState -ne 'Responsive') { return 'Inconclusive' }
    if ($Notice -eq 'SignedOut') { return 'ObservedHealthy' }
    if ($Notice -in 'SignedOutExpiring','SignedOutUpdate','SignedOutExpiringUpdate') { return 'UpdateRequired' }
    return 'Inconclusive'
}

function Get-HcWindowNotice {
    param([IntPtr]$Window, [int]$ClientId)

    # A provider can block inside an individual UIA call. Give UIA its own
    # windowless Windows PowerShell process and stop only that worker at timeout.
    $workerBody = @'
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$flags = 0
try {
    Add-Type -AssemblyName UIAutomationTypes, UIAutomationClient -ErrorAction Stop
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $root = [Windows.Automation.AutomationElement]::FromHandle([IntPtr]$targetWindow)
    if ($null -eq $root -or $root.Current.ProcessId -ne $targetProcess) { exit 14 }
    $walker = [Windows.Automation.TreeWalker]::RawViewWalker
    $pending = New-Object 'System.Collections.Generic.Queue[object]'
    $pending.Enqueue(@($root, 0))
    $forms = @{}
    $visited = 0
    $limit = 256
    while ($pending.Count -gt 0 -and $timer.ElapsedMilliseconds -lt 2500) {
        $entry = $pending.Dequeue()
        $element = $entry[0]
        $document = $entry[1]
        $visited++
        $properties = $element.Current
        if ($properties.ProcessId -ne $targetProcess) { continue }
        $role = $properties.ControlType.ProgrammaticName
        if ($role -in 'ControlType.Document','ControlType.Window') { $document = $visited }
        # Classify only visible labels, never a field's Value or text range.
        if (!$properties.IsOffscreen) {
            if ($visited -gt 1) { $flags = $flags -bor 131072 }
            if ($role -eq 'ControlType.Window') {
                $pattern = $null
                if ($element.TryGetCurrentPattern([Windows.Automation.WindowPattern]::Pattern, [ref]$pattern) -and $pattern.Current.IsModal) {
                    $flags = $flags -bor 65536
                }
            }
            if ($role -eq 'ControlType.Document') { $flags = $flags -bor 262144 }
            if ($role -eq 'ControlType.Button') { $flags = $flags -bor 524288 }
            if ($role -eq 'ControlType.Edit') { $flags = $flags -bor 1048576 }
            if ($role -eq 'ControlType.Text') { $flags = $flags -bor 2097152 }
            $label = 0
            if (!$properties.IsPassword) {
                $label = Get-HcNoticeFlags $properties.Name
                if ($role -eq 'ControlType.Edit' -and !$label -and $null -ne $properties.LabeledBy) {
                    $label = Get-HcNoticeFlags $properties.LabeledBy.Current.Name
                }
            }
            $control = Get-HcFormControlFlags $label $role $properties.IsEnabled $properties.IsPassword
            $flags = $flags -bor $label -bor $control
            if ($control) {
                $forms[$document] = ([int]$forms[$document]) -bor $control
                if ($forms[$document] -eq 28672) { $flags = $flags -bor 32768 }
            }
            if ($flags -band 1) { exit 11 }
        }
        $child = $walker.GetFirstChild($element)
        while ($null -ne $child) {
            if (($visited + $pending.Count) -ge $limit -or $timer.ElapsedMilliseconds -ge 2500) {
                $flags = $flags -bor 4
                break
            }
            $pending.Enqueue(@($child, $document))
            $child = $walker.GetNextSibling($child)
        }
    }
    if ($pending.Count -gt 0) { $flags = $flags -bor 4 }
} catch {
    $flags = $flags -bor 4
}
exit (10 + $flags)
'@
    $worker = $null
    try {
        $inv = [Globalization.CultureInfo]::InvariantCulture
        $seed = '$targetWindow = [long]' + $Window.ToInt64().ToString($inv) + [Environment]::NewLine +
            '$targetProcess = [int]' + $ClientId.ToString($inv) + [Environment]::NewLine
        $seed += 'function Get-HcNoticeFlags {' + ${function:Get-HcNoticeFlags}.ToString() + '}' + [Environment]::NewLine
        $seed += 'function Get-HcFormControlFlags {' + ${function:Get-HcFormControlFlags}.ToString() + '}' + [Environment]::NewLine
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($seed + $workerBody))
        $start = New-Object Diagnostics.ProcessStartInfo
        $start.FileName = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
        $start.Arguments = '-NoLogo -NoProfile -NonInteractive -MTA -EncodedCommand ' + $encoded
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        $worker = [Diagnostics.Process]::Start($start)
        if (!$worker.WaitForExit(5000)) { return 'TimedOut' }
        $notice = Resolve-HcWindowNotice $worker.ExitCode
        $blocked = $Window -ne [IntPtr]::Zero -and [HaloCord.Smoke.WindowProbe]::HasDialog($Window, $ClientId)
        if ($env:RUNNER_ENVIRONMENT -eq 'github-hosted' -and $notice -notin 'Unavailable','SignedOut') {
            $bits = $worker.ExitCode - 10
            $hints = @('action','identity','password','heading','register','passkey')
            $present = for ($i = 0; $i -lt $hints.Count; $i++) {
                if ($bits -band (16 -shl $i)) { $hints[$i] }
            }
            $types = @('submit','identity-input','protected-input','form','dialog','children','document','button','edit','text','dismiss','browser')
            $roles = for ($i = 0; $i -lt $types.Count; $i++) {
                if ($bits -band (4096 -shl $i)) { $types[$i] }
            }
            Write-Host "Test window $notice markers [$($present -join ',')] roles [$($roles -join ',')] dialog=$blocked expiring=$(!!($bits -band 8)) update=$(!!($bits -band 2))."
        }
        if ($blocked -and $notice -notin 'Expired','PatchError','GraphicsError','NetworkError','Verification','UnsupportedBuild') { return 'Dialog' }
        return $notice
    } catch {
        return 'Unavailable'
    } finally {
        if ($null -ne $worker) {
            try {
                if (!$worker.HasExited) {
                    $worker.Kill()
                    $null = $worker.WaitForExit(1000)
                }
            } catch [InvalidOperationException] {
                # The worker can exit between HasExited and Kill.
            } catch [ComponentModel.Win32Exception] {
                if (!$worker.HasExited) { throw 'Could not stop the bounded UI Automation worker.' }
            } finally {
                $worker.Dispose()
            }
        }
    }
}

function Get-HcWindowFault {
    param([object[]]$Samples)

    $last = $Samples[-1]
    $identities = @($samples.Identity | Sort-Object -Unique)
    $windows = @($samples.Window | ForEach-Object { $_.ToInt64() } | Sort-Object -Unique)
    $geometry = @($samples.Geometry | Sort-Object -Unique)
    $hung = @($Samples | Where-Object Health -eq 'Hung').Count

    $fault = $null
    if ($identities.Count -eq 1 -and $last.Identity -in 'Exited', 'ImageMismatch', 'LoaderMismatch') {
        $fault = $last.Identity
    } elseif ($identities.Count -eq 1 -and $last.Identity -eq 'Matched' -and $windows.Count -eq 1) {
        if ($hung -eq $samples.Count) { $fault = 'Hung' }
        elseif ($geometry.Count -eq 1 -and $last.Geometry -in
            'NoMainWindow', 'Minimized', 'Hidden', 'Cloaked', 'EmptyClient', 'EmptyFrame', 'OffMonitor') {
            $fault = $last.Geometry
        }
    }
    return $fault
}

function Invoke-HcWindowProbe {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][ValidateSet('first-open', 'reopen')][string]$Stage,
        [Parameter(Mandatory)][ValidateCount(3, 3)][Diagnostics.Process[]]$Clients,
        [Parameter(Mandatory)][ValidateCount(3, 3)][string[]]$Images,
        [Parameter(Mandatory)][ValidateCount(3, 3)][string[]]$Loaders
    )

    if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or
        [Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
        throw 'The native window probe requires a disposable hosted Windows runner.'
    }
    if (@($Clients.Id | Sort-Object -Unique).Count -ne 3) {
        throw 'The native window probe requires three distinct running copies.'
    }
    if (-not ('HaloCord.Smoke.WindowProbe' -as [type])) {
        Add-Type -ErrorAction Stop -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace HaloCord.Smoke
{
    public static class WindowProbe
    {
        public sealed class Sample
        {
            public string Health = "Unknown";
            public string Geometry = "Unknown";
            public int X, Y, Width, Height;
            public bool Maximized;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct Rect { public int Left, Top, Right, Bottom; }

        [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
        [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")] private static extern bool IsWindowEnabled(IntPtr window);
        [DllImport("user32.dll")] private static extern IntPtr GetWindow(IntPtr window, uint command);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)]
        private static extern int GetClassName(IntPtr window, System.Text.StringBuilder name, int capacity);
        private delegate bool Visitor(IntPtr window, IntPtr data);
        [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor callback, IntPtr data);
        [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll")] private static extern bool IsZoomed(IntPtr window);
        [DllImport("user32.dll")] private static extern bool IsHungAppWindow(IntPtr window);
        [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr window, out Rect rect);
        [DllImport("user32.dll")] private static extern IntPtr MonitorFromWindow(IntPtr window, uint flags);

        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute", ExactSpelling = true)]
        private static extern int GetDwmFlag(IntPtr window, uint attribute, out uint value, uint size);

        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute", ExactSpelling = true)]
        private static extern int GetDwmRect(IntPtr window, uint attribute, out Rect rect, uint size);

        public static bool OwnedBy(IntPtr window, int processId)
        {
            uint owner;
            return GetWindowThreadProcessId(window, out owner) != 0 && owner == (uint)processId;
        }

        public static bool HasDialog(IntPtr window, int processId)
        {
            if (!OwnedBy(window, processId) || !IsWindowEnabled(window)) return true;
            const uint Owner = 4;
            // Native message boxes may be unowned, or be the "main" window.
            var name = new System.Text.StringBuilder(64);
            return !EnumWindows(delegate(IntPtr candidate, IntPtr unused) {
                if (!IsWindowVisible(candidate) || !OwnedBy(candidate, processId)) return true;
                if (GetWindow(candidate, Owner) == window) return false;
                return GetClassName(candidate, name, name.Capacity) == 0 || name.ToString() != "#32770";
            }, IntPtr.Zero);
        }

        public static Sample Read(IntPtr window, int processId)
        {
            Sample sample = new Sample();
            if (window == IntPtr.Zero)
            {
                sample.Geometry = "NoMainWindow";
                return sample;
            }
            if (!OwnedBy(window, processId))
                return sample;

            sample.Health = IsHungAppWindow(window) ? "Hung" : "NotHung";
            sample.Maximized = IsZoomed(window);
            sample.Geometry = ReadGeometry(window, sample);
            return OwnedBy(window, processId) ? sample : new Sample();
        }

        private static string ReadGeometry(IntPtr window, Sample sample)
        {
            if (IsIconic(window)) return "Minimized";
            if (!IsWindowVisible(window)) return "Hidden";

            const uint DwmCloaked = 14;
            const uint DwmExtendedFrameBounds = 9;
            uint cloaked;
            if (GetDwmFlag(window, DwmCloaked, out cloaked, sizeof(uint)) != 0)
                return "Unknown";
            if (cloaked != 0) return "Cloaked";

            Rect client;
            if (!GetClientRect(window, out client)) return "Unknown";
            if (client.Right <= client.Left || client.Bottom <= client.Top) return "EmptyClient";

            Rect frame;
            if (GetDwmRect(window, DwmExtendedFrameBounds, out frame, (uint)Marshal.SizeOf(typeof(Rect))) != 0)
                return "Unknown";
            sample.X = frame.Left;
            sample.Y = frame.Top;
            sample.Width = frame.Right - frame.Left;
            sample.Height = frame.Bottom - frame.Top;
            if (sample.Width <= 0 || sample.Height <= 0) return "EmptyFrame";

            const uint MonitorDefaultToNull = 0;
            return MonitorFromWindow(window, MonitorDefaultToNull) == IntPtr.Zero ? "OffMonitor" : "Visible";
        }
    }
}
'@
    }

    $roles = 'main', 'peer-2', 'peer-3'
    $series = @(@(), @(), @())
    foreach ($round in 1..3) {
        for ($index = 0; $index -lt 3; $index++) {
            $series[$index] += @(Get-HcWindowSample -Client $Clients[$index] -Image $Images[$index] -Loader $Loaders[$index])
        }
        if ($round -lt 3) { Start-Sleep -Seconds 2 }
    }

    $failures = @()
    for ($index = 0; $index -lt 3; $index++) {
        $samples = $series[$index]
        $last = $samples[-1]
        $role = $roles[$index]
        $hung = @($samples | Where-Object Health -eq 'Hung').Count
        $responding = @($samples | Where-Object Health -eq 'NotHung').Count
        $visible = @($samples | Where-Object Geometry -eq 'Visible').Count
        $fault = Get-HcWindowFault -Samples $samples
        if ($fault) { $failures += "$role=$fault" }
        $healthy = @($samples | Where-Object {
            $_.Window -eq $last.Window -and $_.Geometry -eq 'Visible' -and $_.Health -eq 'NotHung'
        }).Count
        $check = if ($fault) { 'Failed' }
            elseif ($last.Geometry -eq 'Visible' -and $last.Health -eq 'NotHung' -and $healthy -ge 2) { 'Responsive' }
            else { 'Inconclusive' }

        $notice = 'NotSampled'
        if (!$fault -and $last.Identity -eq 'Matched' -and $last.Health -eq 'NotHung' -and $last.Geometry -eq 'Visible') {
            $clientId = $Clients[$index].Id
            if ([HaloCord.Smoke.WindowProbe]::OwnedBy($last.Window, $clientId)) {
                foreach ($pass in 1..3) {
                    if ($pass -gt 1) { Start-Sleep -Milliseconds 750 }
                    if (![HaloCord.Smoke.WindowProbe]::OwnedBy($last.Window, $clientId)) { $notice = 'Inconclusive'; break }
                    $notice = Get-HcWindowNotice -Window $last.Window -ClientId $clientId
                    if (![HaloCord.Smoke.WindowProbe]::OwnedBy($last.Window, $clientId)) { $notice = 'Inconclusive'; break }
                    if ($notice -match '^(SignedOut|Expired|PatchError|UnsupportedBuild|GraphicsError)') { break }
                }
            }
        }

        # Only fixed categories and numeric values leave the probe.
        [pscustomobject][ordered]@{
            Stage = $Stage
            Role = $role
            WindowCheck = Resolve-HcWindowCheck $check $notice
            WindowState = $check
            Identity = $last.Identity
            Geometry = $last.Geometry
            VisibleSamples = $visible
            NotHungSamples = $responding
            HungSamples = $hung
            PrivateBytes = @($samples | ForEach-Object { $_.PrivateBytes })
            X = $(if ($last.Geometry -eq 'Visible') { $last.Frame.X })
            Y = $(if ($last.Geometry -eq 'Visible') { $last.Frame.Y })
            Width = $(if ($last.Geometry -eq 'Visible') { $last.Frame.Width })
            Height = $(if ($last.Geometry -eq 'Visible') { $last.Frame.Height })
            Maximized = $(if ($last.Geometry -eq 'Visible') { $last.Frame.Maximized })
            Notice = $notice
            Fault = $fault
        }
    }
    if ($failures.Count) { throw ('Persistent native window failure: ' + ($failures -join ', ')) }
}
