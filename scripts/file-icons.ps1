param([string]$Version = '5.41.0')
$ErrorActionPreference = 'Stop'
$repository = Split-Path $PSScriptRoot
$out = Join-Path $repository 'assets\file-icons'
$own = @{
    names = @{
        helm = 'chart.yaml', 'chart.lock', 'values.yaml', 'helmfile.yaml'
        kubernetes = 'kustomization.yaml', 'kustomization.yml'
        console = '.bashrc', '.bash_profile', '.bash_aliases', '.profile', '.zshrc', '.zprofile'
        json = , '.swcrc'
    }
    endings = @{
        word = 'docm', 'dotx', 'dotm'
        table = 'xltx', 'xltm'
        certificate = 'pfx', 'p12'
    }
}
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem, System.Web.Extensions
$plain = New-Object Text.UTF8Encoding $false
$package = Join-Path ([IO.Path]::GetTempPath()) "lattice-file-icons-$PID.vsix"
try {
    Invoke-WebRequest -UseBasicParsing -OutFile $package "https://github.com/material-extensions/vscode-material-icon-theme/releases/download/v$Version/material-icon-theme-$Version.vsix"
    $zip = [IO.Compression.ZipFile]::OpenRead($package)
    try {
        function Read-Entry($name) {
            $reader = New-Object IO.StreamReader $zip.GetEntry("extension/$name").Open()
            try { $reader.ReadToEnd() } finally { $reader.Dispose() }
        }
        $parser = New-Object Web.Script.Serialization.JavaScriptSerializer
        $parser.MaxJsonLength = [int]::MaxValue
        $theme = $parser.DeserializeObject((Read-Entry 'dist/material-icons.json'))
        $tables = New-Object 'Collections.Generic.SortedDictionary[string,object]' ([StringComparer]::Ordinal)
        $wanted = New-Object 'Collections.Generic.SortedSet[string]' ([StringComparer]::Ordinal)
        foreach ($name in 'file', 'folder', 'folder-open') { $wanted.Add($name) | Out-Null }
        foreach ($pair in ('names', 'fileNames'), ('endings', 'fileExtensions'), ('folders', 'folderNames')) {
            $table = New-Object 'Collections.Generic.SortedDictionary[string,string]' ([StringComparer]::Ordinal)
            foreach ($known in $theme[$pair[1]].GetEnumerator()) {
                $key = $known.Key.ToLowerInvariant()
                if ($pair[0] -eq 'folders') { $key = $key.TrimStart('.', '_', '-').TrimEnd('_') }
                if ($table.ContainsKey($key) -and $table[$key] -cne $known.Value) { throw "$key has two icons." }
                $table[$key] = $known.Value
            }
            if ($own[$pair[0]]) {
                foreach ($added in $own[$pair[0]].GetEnumerator()) { foreach ($key in $added.Value) { $table[$key] = $added.Key } }
            }
            $tables[$pair[0]] = $table
            foreach ($icon in $table.Values) {
                $wanted.Add($icon) | Out-Null
                if ($pair[0] -eq 'folders') { $wanted.Add("$icon-open") | Out-Null }
            }
        }
        foreach ($icon in @($wanted)) { if ($theme['iconDefinitions'].ContainsKey("${icon}_light")) { $wanted.Add("${icon}_light") | Out-Null } }
        $pictures = foreach ($icon in $wanted) {
            $svg = (Read-Entry "icons/$(Split-Path -Leaf $theme['iconDefinitions'][$icon]['iconPath'])").Trim() -replace '\s*[\r\n]+\s*', ' '
            $svg = $svg -replace '(?<=[":])#([0-9a-fA-F])([0-9a-fA-F])([0-9a-fA-F])\b', '#$1$1$2$2$3$3'
            if ($svg -notmatch 'viewBox="(\S+) (\S+) (\S+) (\S+)"') { throw "$icon has no viewBox." }
            $x, $y, $width, $height = 1..4 | ForEach-Object { [double]::Parse($Matches[$_], [cultureinfo]::InvariantCulture) }
            if ($width -ne $height) {
                $side = [Math]::Max($width, $height)
                $square = ($x - ($side - $width) / 2), ($y - ($side - $height) / 2), $side, $side | ForEach-Object { $_.ToString([cultureinfo]::InvariantCulture) }
                $svg = $svg.Replace($Matches[0], "viewBox=`"$square`"")
            }
            "$icon $svg"
        }
        $licence = Read-Entry 'LICENSE.txt'
    } finally { $zip.Dispose() }
} finally { Remove-Item $package -ErrorAction SilentlyContinue }
$groups = foreach ($table in $tables.GetEnumerator()) {
    $rows = foreach ($row in $table.Value.GetEnumerator()) { "    $($parser.Serialize($row.Key)): `"$($row.Value)`"" }
    "  `"$($table.Key)`": {`n$($rows -join ",`n")`n  }"
}
New-Item -ItemType Directory -Force $out | Out-Null
[IO.File]::WriteAllText((Join-Path $out 'names.json'), "{`n$($groups -join ",`n")`n}`n", $plain)
[IO.File]::WriteAllText((Join-Path $out 'pictures.txt'), "$($pictures -join "`n")`n", $plain)
[IO.File]::WriteAllText((Join-Path $repository 'assets\licences\material-icon-theme.txt'), "$(($licence -replace "`r`n?", "`n").Trim())`n", $plain)
"$($pictures.Count) pictures"
