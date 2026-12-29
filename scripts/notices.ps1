param([switch]$Check)
$ErrorActionPreference = 'Stop'
$repository = Split-Path $PSScriptRoot
$notices = Join-Path $repository 'THIRD-PARTY-NOTICES.txt'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Push-Location $repository
try {
    $built = cargo tree --locked --target x86_64-pc-windows-msvc --target x86_64-unknown-linux-gnu -e normal --prefix none -f '{p}' | ForEach-Object { ($_ -split ' ')[0, 1] -join ' ' }
    if ($LASTEXITCODE) { throw 'The list of packages could not be read.' }
    $metadata = cargo metadata --locked --format-version 1
    if ($LASTEXITCODE) { throw 'The packages could not be read.' }
} finally { Pop-Location }
Add-Type -AssemblyName System.Web.Extensions
$reader = New-Object Web.Script.Serialization.JavaScriptSerializer
$reader.MaxJsonLength = [int]::MaxValue
$known = [Collections.Generic.HashSet[string]][string[]]$built
$packages = @($reader.DeserializeObject($metadata)['packages'] | Where-Object { $_['name'] -ne 'lattice' -and $known.Contains("$($_['name']) v$($_['version'])") })
$sorted = New-Object 'Collections.Generic.SortedDictionary[string,object]' ([StringComparer]::Ordinal)
foreach ($package in $packages) { $sorted["$($package['name']) $($package['version'])"] = $package }

function Find-Texts($folder) {
    Get-ChildItem $folder -File | Where-Object Name -Match '^(licen[cs]e|copying|notice|unlicense|copyright)' | ForEach-Object FullName
}

$groups = New-Object 'Collections.Generic.SortedDictionary[string,object]' ([StringComparer]::Ordinal)
$order = New-Object Collections.Generic.List[string]
function Add-Text($name, $path) {
    $text = ([IO.File]::ReadAllText($path) -replace "`r`n?", "`n" -replace '[ \t]+(?=\n)', '').Trim()
    if (-not $groups.ContainsKey($text)) {
        $groups[$text] = New-Object Collections.Generic.List[string]
        $order.Add($text)
    }
    if (-not $groups[$text].Contains($name)) { $groups[$text].Add($name) }
}
$list = foreach ($name in $sorted.Keys) {
    $package = $sorted[$name]
    $folder = Split-Path $package['manifest_path']
    $texts = @(Find-Texts $folder)
    if (-not $texts -and $package['source'] -notlike 'registry+*') { $texts = @(Find-Texts (Split-Path (Split-Path $folder))) }
    if (-not $texts) { $texts = @(Join-Path $repository "assets\licences\$($package['repository'] -replace '/tree/.*|\.git$' -replace '.*/').txt") }
    $mit = @($texts -match '[-_.]MIT[^\\]*$')
    if ($mit -and $package['license'] -match 'MIT' -and $package['license'] -notmatch 'AND') { $texts = $mit }
    $inside = Join-Path $folder 'THIRD_PARTY_LICENSES'
    if (Test-Path $inside) { $texts += Get-ChildItem $inside -Recurse -File | ForEach-Object FullName }
    foreach ($path in $texts) { Add-Text $name $path }
    $place = $package['repository']
    if (-not $place) { $place = "https://crates.io/crates/$($package['name'])" }
    "$name`n    $($package['license'])`n    $place"
}
Add-Text 'Microsoft Edge WebView2 loader' (Join-Path $repository 'assets\licences\webview2-sdk.txt')
Add-Text 'Material Symbols' (Join-Path $repository 'assets\licences\material-symbols.txt')
Add-Text 'Material Icon Theme' (Join-Path $repository 'assets\licences\material-icon-theme.txt')
foreach ($palette in 'Catppuccin', 'Gruvbox', 'Nord', 'Tokyo Night') { Add-Text $palette (Join-Path $repository "assets\licences\$($palette.ToLower() -replace ' ', '-').txt") }

$line = '-' * 80
$out = @(
    "Lattice`nCopyright (c) 2026 Project Graphite contributors`nMIT License. The full text is in the file LICENSE next to this one."
    "This file lists the software by other people that Lattice and its beacon-hook contain, on Windows, on`nLinux or on both, with the licence of each and then the licence texts. Where a package offers a choice of licences, Lattice uses`nit under MIT when that is one of them. The address below each package is where its source code is."
    "$line`nALSO INSIDE`n$line"
    "The Rust standard library`n    MIT OR Apache-2.0`n    Copyright (c) The Rust Project contributors`n    https://github.com/rust-lang/rust"
    "SQLite`n    Public domain`n    https://www.sqlite.org/copyright.html"
    "Lucide icons, partly from Feather`n    ISC AND MIT, in the texts below under gpui-kit-assets`n    https://lucide.dev"
    "Material Symbols, the second set of side bar icons`n    Apache-2.0, in the texts below`n    https://github.com/google/material-design-icons"
    "Material Icon Theme, the coloured file and folder icons`n    MIT, in the texts below`n    https://github.com/material-extensions/vscode-material-icon-theme"
    "Catppuccin by the Catppuccin contributors. The Catppuccin theme is based on it, with some colours changed`n    MIT, in the texts below`n    https://github.com/catppuccin/palette"
    "Gruvbox by Pavel Pertsev. The Gruvbox theme is based on it, with some colours changed`n    MIT, in the texts below`n    https://github.com/morhetz/gruvbox"
    "Nord by Sven Greb. The Nord theme is based on it, with some colours changed`n    MIT, in the texts below`n    https://github.com/nordtheme/nord"
    "Tokyo Night by Enkia. The Tokyo Night theme is based on it, with some colours changed`n    MIT, in the texts below`n    https://github.com/tokyo-night/tokyo-night-vscode-theme"
    "Microsoft Edge WebView2 loader, on Windows`n    BSD-3-Clause, in the texts below`n    https://developer.microsoft.com/microsoft-edge/webview2"
    "$line`nPACKAGES`n$line"
    ($list -join "`n`n")
    foreach ($text in $order) { "$line`n$($groups[$text] -join ', ')`n$line`n`n$text" }
) -join "`n`n"
$out = "$out`n"
if ($Check) {
    if (-not (Test-Path $notices) -or ([IO.File]::ReadAllText($notices) -replace "`r`n", "`n") -cne $out) { throw 'THIRD-PARTY-NOTICES.txt is out of date. Run scripts\notices.ps1.' }
    return
}
[IO.File]::WriteAllText($notices, $out, (New-Object Text.UTF8Encoding $false))
"$($sorted.Count) packages, $($order.Count) texts"
