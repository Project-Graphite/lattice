$ErrorActionPreference = 'Stop'
$repository = Split-Path $PSScriptRoot
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Lattice'
$program = Join-Path $folder 'lattice.exe'
$manifest = Join-Path $repository 'Cargo.toml'
$beacon = Join-Path $repository 'target\beacon'
cargo build --release --locked --manifest-path $manifest
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$tag = [regex]::Match((Get-Content $manifest -Raw), 'beacon-cli = .*tag = "([^"]+)"').Groups[1].Value
cargo install --locked --git https://github.com/Project-Graphite/beacon --tag $tag --root $beacon beacon-hook
if ($LASTEXITCODE) { exit $LASTEXITCODE }
New-Item -ItemType Directory -Force $folder | Out-Null
Remove-Item (Join-Path $folder '*.old') -ErrorAction SilentlyContinue
$running = Get-Process lattice -ErrorAction SilentlyContinue | Where-Object Path -EQ $program
if ($running) { Move-Item $program "$program.$($running[0].Id).old" }
Copy-Item (Join-Path $repository 'target\release\lattice.exe'), (Join-Path $beacon 'bin\beacon-hook.exe') $folder -Force
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Lattice.lnk'))
$shortcut.TargetPath = $program
$shortcut.WorkingDirectory = $env:USERPROFILE
$shortcut.Description = 'Agents, terminals, folders, the web and Strata in one window'
$shortcut.Save()
"Installed $program"
if ($running) { 'Lattice is open. Close it and open it again to use the new version.' }
