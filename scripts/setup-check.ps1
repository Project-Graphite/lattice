param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This check installs and removes Lattice under its real name, so it only runs on GitHub.' }
$began = Get-Date
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Lattice'
$program = Join-Path $folder 'lattice.exe'
$data = Join-Path $env:LOCALAPPDATA 'Lattice'
$state = Join-Path $data 'state.json'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{7C2B1B0E-5B0C-4C38-9C0B-2F1D7B9E6A41}_is1'
$silent = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
Add-Type -Namespace Own -Name Windows -MemberDefinition '[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string kind, string title);'

function Wait-Until($problem, $ready, $seconds = 60) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $ready)) {
        if ((Get-Date) -gt $until) { throw "$problem after $seconds seconds." }
        Start-Sleep -Milliseconds 500
    }
}

function Install-Setup {
    $code = (Start-Process $Setup $silent -PassThru -Wait).ExitCode
    if ($code -or -not (Test-Path $program) -or -not (Test-Path $entry)) { throw "The setup did not install Lattice. It ended with $code." }
}

function Get-Lattice { Get-CimInstance Win32_Process -Filter "Name = 'lattice.exe'" | Where-Object CommandLine -NotMatch ' --' }

function Stop-Lattice {
    $id = (Get-Lattice).ProcessId
    Stop-Process -Id $id -Force
    Wait-Process -Id $id -Timeout 30 -ErrorAction SilentlyContinue
    $id
}

function Get-SessionCount { (Start-Process $program '--keepers' -WindowStyle Hidden -PassThru -Wait).ExitCode }

function Get-Remaining {
    foreach ($known in $held) { Get-CimInstance Win32_Process -Filter "ProcessId = $($known.ProcessId)" | Where-Object CreationDate -EQ $known.CreationDate }
}

function Assert-Kept($when) {
    $count = Get-SessionCount
    if ($count -ne 1) { throw "$when, the keeper holds $count sessions instead of 1." }
    if (@(Get-Remaining).Count -ne $held.Count) { throw "$when, the shell is not the same process any more." }
    "${when}: the same shell still runs"
}

function Wait-Lattice($problem, $before) {
    Wait-Until $problem {
        $now = Get-Lattice
        $now -and $now.ProcessId -ne $before -and [Own.Windows]::FindWindowW('GpuiFast::Window', [NullString]::Value) -ne [IntPtr]::Zero
    }
    Start-Sleep 5
}

function Save-Evidence {
    $evidence = Join-Path $env:RUNNER_TEMP 'setup-check'
    New-Item -ItemType Directory -Force $evidence | Out-Null
    $all = @(Get-CimInstance Win32_Process)
    $own = @($all | Where-Object Name -Like 'lattice*')
    $below = @($all | Where-Object { $_.ParentProcessId -in $own.ProcessId -and $_.ProcessId -notin $own.ProcessId })
    $told = @($own | ForEach-Object { "$($_.ProcessId) under $($_.ParentProcessId): $($_.CommandLine -replace '( --\S+).*', '$1')" }) + @($below | ForEach-Object { "$($_.ProcessId) under $($_.ParentProcessId): $($_.Name)" })
    Set-Content (Join-Path $evidence 'processes.txt') $told
    'Processes of Lattice:', $told
    if (Test-Path $state) {
        Copy-Item $state $evidence
        'Its saved state:', (Get-Content $state -Raw)
    }
    try {
        Add-Type -AssemblyName System.Drawing, System.Windows.Forms
        $screen = [Windows.Forms.SystemInformation]::VirtualScreen
        $picture = New-Object Drawing.Bitmap $screen.Width, $screen.Height
        [Drawing.Graphics]::FromImage($picture).CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
        $picture.Save((Join-Path $evidence 'screen.png'))
    } catch { "No picture of the screen: $_" }
}

try {
    foreach ($place in (Get-MpPreference).ExclusionPath) { Remove-MpPreference -ExclusionPath $place }
    Set-MpPreference -DisableRealtimeMonitoring $false -DisableBehaviorMonitoring $false -DisableIOAVProtection $false -DisableBlockAtFirstSeen $false -MAPSReporting Advanced
    Wait-Until 'It is still off' { (Get-MpComputerStatus).RealTimeProtectionEnabled } 30
} catch { "This machine does not allow Defender's real-time protection, so the rest runs without it. $_" }
Get-MpComputerStatus -ErrorAction Continue | Format-List AMRunningMode, RealTimeProtectionEnabled, BehaviorMonitorEnabled, AntivirusSignatureVersion
"Excluded from Defender: $((Get-MpPreference -ErrorAction Continue).ExclusionPath -join ', ')"

$found = @()
try {
    Install-Setup
    'Installed'
    New-Item -ItemType Directory -Force $data | Out-Null
    [IO.File]::WriteAllText((Join-Path $data 'settings.json'), '{"check_updates":false}')
    [IO.File]::WriteAllText($state, '{"panes":{"pane":{"tabs":[{"kind":"shell","cwd":null}],"active":1}},"welcomed":true,"toured":true}')
    Start-Process $program
    Wait-Lattice 'Lattice did not open'
    Wait-Until 'The keeper does not hold the shell' { (Get-SessionCount) -eq 1 }
    Wait-Until 'Lattice did not save which terminal the tab shows' { (Get-Content $state -Raw -ErrorAction SilentlyContinue) -match '"kept":\s*"\w+"' }
    $keeper = Get-CimInstance Win32_Process -Filter "Name = 'lattice.exe'" | Where-Object CommandLine -Match ' --keeper '
    $held = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($keeper.ProcessId)" | Where-Object CreationDate -GE $keeper.CreationDate)
    if ($held.Count -ne 2 -or $held.Name -notcontains 'conhost.exe') { throw "The keeper should have a shell and its conhost.exe, but has: $($held.Name -join ', ')" }
    "The keeper holds: $($held.Name -join ', ')"

    Wait-Lattice 'Lattice did not come back by itself' (Stop-Lattice)
    Assert-Kept 'After a crash'

    Install-Setup
    Assert-Kept 'After installing over it'
    $before = Stop-Lattice
    Start-Process $program
    Wait-Lattice 'The newly installed Lattice did not open' $before
    Assert-Kept 'In the newly installed Lattice'

    Stop-Lattice | Out-Null
    Assert-Kept 'With the keeper alone'
    $code = (Start-Process (Join-Path $folder 'unins000.exe') $silent -PassThru -Wait).ExitCode
    if ($code) { throw "The uninstaller ended with $code." }
    Wait-Until 'The shell or its conhost.exe still runs' { -not (Get-Remaining) } 30
    Wait-Until 'A lattice.exe still runs' { -not (Get-Process 'lattice*' -ErrorAction SilentlyContinue) } 30
    Wait-Until "$folder is still there" { -not (Test-Path $folder) } 30
    if (Test-Path $entry) { throw 'The registry entry of Lattice is still there.' }
    'Uninstalled, and nothing of it stayed'
} catch {
    Save-Evidence
    throw
} finally {
    try { $found = @(Get-MpThreatDetection | Where-Object InitialDetectionTime -GE $began) } catch { "Defender's findings could not be read. $_" }
    "Defender found since the start: $($found.Count)"
    foreach ($threat in $found) { "$((Get-MpThreat -ThreatID $threat.ThreatID -ErrorAction SilentlyContinue).ThreatName) in $($threat.Resources -join ', ')" }
}
if ($found.Resources -match 'lattice|beacon-hook') { throw 'Defender took something of Lattice for a threat.' }
