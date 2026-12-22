$ErrorActionPreference = 'Stop'
$repository = Split-Path $PSScriptRoot
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Lattice'
$program = Join-Path $folder 'lattice.exe'
if (Get-Process lattice -ErrorAction SilentlyContinue | Where-Object Path -EQ $program) {
    throw 'Close Lattice first.'
}
cargo build --release --locked --manifest-path (Join-Path $repository 'Cargo.toml')
if ($LASTEXITCODE) { exit $LASTEXITCODE }
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item (Join-Path $repository 'target\release\lattice.exe') $program -Force
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Lattice.lnk'))
$shortcut.TargetPath = $program
$shortcut.WorkingDirectory = $env:USERPROFILE
$shortcut.Description = 'Agents, terminals, folders, the web and Strata in one window'
$shortcut.Save()
"Installed $program"
