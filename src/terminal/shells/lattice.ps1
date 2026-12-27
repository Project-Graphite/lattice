if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage') {
    & {
        $lattice = @{
            Tag    = $env:LATTICE_TAG
            Number = 1
            Line   = ''
            Error  = $null
            Result = ';;'
            Watch  = New-Object Diagnostics.Stopwatch
            Prompt = $function:prompt
            Read   = $function:PSConsoleHostReadLine
        }
        Remove-Item Env:LATTICE_TAG
        if (!$lattice.Read) { $lattice.Number = 0 }
        $lattice.Link = { param($uri) '{0}]8;;{1}{2}' -f [char]27, $uri, [char]7 }
        $function:global:prompt = {
            $passed = $?
            $code = $global:LASTEXITCODE
            Set-StrictMode -Off
            if ($null -eq $lattice.Result) {
                $lattice.Result = ';;'
                if (![string]::IsNullOrWhiteSpace($lattice.Line)) {
                    $ended = 1
                    if ($passed) { $ended = 0 }
                    elseif ($code -and [object]::ReferenceEquals($lattice.Error, $global:Error[0])) { $ended = $code }
                    $command = ''
                    if ($lattice.Line.Length -lt 8000) { $command = [uri]::EscapeDataString($lattice.Line) }
                    $lattice.Result = '{0};{1};{2}' -f $ended, $lattice.Watch.ElapsedMilliseconds, $command
                }
            }
            $folder = $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath
            $adds = ''
            $reads = 'Microsoft.PowerShell.PSConsoleReadLine' -as [type]
            if ($lattice.Read -and $reads) {
                $enter = foreach ($key in $reads::GetKeyHandlers($true, $false)) {
                    if ($key.Key -in 'Shift+Enter', '<Shift+Enter>') { $key.Function }
                }
                if ($enter -and !(@($enter) -ne 'AddLine').Count) { $adds = 'lines' }
            }
            $tag = '{0};{1};{2};{3};{4}' -f $lattice.Tag, $lattice.Number, [uri]::EscapeDataString($folder), $lattice.Result, $adds
            if (!$passed) { Write-Error 'failed' -ErrorAction Ignore }
            $shown = [string](& $lattice.Prompt)
            if (!$shown) { $shown = 'PS>' }
            $typed = ''
            if ($lattice.Read) { $typed = $lattice.Tag }
            (& $lattice.Link $tag) + $shown + (& $lattice.Link $typed)
        }.GetNewClosure()
        if ($lattice.Read) {
            $function:global:PSConsoleHostReadLine = {
                $line = & $lattice.Read
                $Host.UI.Write((& $lattice.Link ''))
                $lattice.Line = $line
                $lattice.Number++
                $lattice.Result = $null
                $lattice.Error = $global:Error[0]
                $lattice.Watch.Restart()
                $line
            }.GetNewClosure()
        }
    }
}
