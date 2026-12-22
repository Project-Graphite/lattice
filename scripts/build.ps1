$ErrorActionPreference = 'Stop'
$repository = Split-Path $PSScriptRoot
$beacon = Join-Path $repository 'target\beacon'
$ready = Join-Path $repository 'target\ready'
$tag = [regex]::Match((Get-Content (Join-Path $repository 'Cargo.toml') -Raw), 'beacon-cli = .*tag = "([^"]+)"').Groups[1].Value
Push-Location $repository
try {
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Lattice did not build.' }
    cargo install --locked --git https://github.com/Project-Graphite/beacon --tag $tag --root $beacon beacon-hook
    if ($LASTEXITCODE) { throw 'Beacon''s helper did not build.' }
} finally { Pop-Location }
if (Test-Path $ready) { Remove-Item $ready -Recurse -Force }
New-Item -ItemType Directory $ready | Out-Null
Copy-Item (Join-Path $repository 'target\release\lattice.exe'), (Join-Path $beacon 'bin\beacon-hook.exe') $ready
Copy-Item (Join-Path $repository 'LICENSE'), (Join-Path $repository 'THIRD-PARTY-NOTICES.txt'), (Join-Path $repository 'PRIVACY.md') $ready
$ready
