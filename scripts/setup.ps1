param([string]$Version, [string]$Program)
$ErrorActionPreference = 'Stop'
$repository = Split-Path $PSScriptRoot
$known = [regex]::Match((Get-Content (Join-Path $repository 'Cargo.toml') -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
if ($Version -and $Version -ne $known) { throw "The tag says $Version, but Cargo.toml says $known." }
$inno = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $inno) { throw 'Install Inno Setup 6 first: winget install JRSoftware.InnoSetup' }
$ready = & (Join-Path $PSScriptRoot 'build.ps1') -Program $Program | Select-Object -Last 1
& $inno /Qp "/DVersion=$known" "/DReady=$ready" "/O$(Join-Path $repository 'dist')" (Join-Path $PSScriptRoot 'setup.iss')
if ($LASTEXITCODE) { throw 'The setup file was not made.' }
