$ErrorActionPreference = 'Stop'
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Lattice'
$program = Join-Path $folder 'lattice.exe'
$ready = & (Join-Path $PSScriptRoot 'build.ps1') | Select-Object -Last 1
New-Item -ItemType Directory -Force $folder | Out-Null
Remove-Item (Join-Path $folder '*.old') -ErrorAction SilentlyContinue
$running = Get-Process lattice -ErrorAction SilentlyContinue | Where-Object Path -EQ $program
if ($running) { Move-Item $program "$program.$($running[0].Id).old" }
Copy-Item (Join-Path $ready '*') $folder -Force
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Lattice.lnk'))
$shortcut.TargetPath = $program
$shortcut.WorkingDirectory = $env:USERPROFILE
$shortcut.Description = 'Agents, terminals, folders, the web and Strata in one window'
$shortcut.Save()
"Installed $program"
if ($running) { 'Lattice is open. Close it and open it again to use the new version.' }
