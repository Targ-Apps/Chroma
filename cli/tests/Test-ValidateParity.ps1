#requires -Version 5.1
# Run with a Windows release of Chroma Server and Git for Windows.
param(
    [Parameter(Mandatory)] [string]$Engine,
    [string]$Bash = "$env:ProgramFiles\Git\bin\bash.exe",
    [string]$ManifestSchema
)
$ErrorActionPreference = 'Stop'
$cli = Split-Path -Parent $PSScriptRoot
$root = Join-Path ([IO.Path]::GetTempPath()) ("chroma parity " + [guid]::NewGuid().ToString('N'))
$project = Join-Path $root 'project'
$install = Join-Path $root 'home'
$utf8 = [Text.UTF8Encoding]::new($false)

function Invoke-Launcher([string]$File, [string]$Arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($File, $Arguments)
    $info.WorkingDirectory = $project
    $info.CreateNoWindow = $true
    $info.UseShellExecute = $false
    $info.EnvironmentVariables['CHROMA_HOME'] = $install.Replace('\', '/')
    $info.EnvironmentVariables.Remove('CHROMA_SCHEMAS')
    $info.EnvironmentVariables['NO_COLOR'] = '1'
    $info.EnvironmentVariables['CHROMA_LOG_LEVEL'] = 'log'
    $info.EnvironmentVariables.Remove('BASH_ENV')
    $info.RedirectStandardOutput = $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $info.StandardErrorEncoding = $utf8
    $child = [Diagnostics.Process]::Start($info)
    try {
        $stdout = $child.StandardOutput.ReadToEndAsync()
        $stderr = $child.StandardError.ReadToEndAsync()
        if (!$child.WaitForExit(30000)) {
            $child.Kill()
            throw "Timeout in $File"
        }
        [pscustomobject]@{
            ExitCode = $child.ExitCode
            Out = Normalize-Log $stdout.Result
            Err = Normalize-Log $stderr.Result
        }
    } finally { $child.Dispose() }
}

function Normalize-Log([string]$Text) {
    # Keep severity, context and every message, including non-log output.
    $Text.Replace([string][char]13, '') -creplace '(?m)^\[Chroma\] [0-9]+  - [^\n]*? (LOG|ERROR|WARN|DEBUG|VERBOSE) \[Validate\]', '$1 [Validate]'
}

function Assert-Parity([string]$Options, [int]$Code, [string]$Message, [switch]$NoWarnings) {
    $win = Invoke-Launcher "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" (
        '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "..\cli\chroma.ps1" ' + $Options)
    $sh = Invoke-Launcher $Bash ('--noprofile --norc ../cli/chroma.sh ' + $Options)
    if ($win.ExitCode -ne $Code -or $sh.ExitCode -ne $Code -or
        $win.Out -cne $sh.Out -or $win.Err -cne $sh.Err -or
        ($NoWarnings -and ($win.Out + $win.Err) -match '\bWARN(?:ING)?\b') -or
        !($win.Out + $win.Err).Contains($Message)) {
        throw "$Options expected $Code and '$Message'. PS $($win.ExitCode) [$($win.Out)] [$($win.Err)] Bash $($sh.ExitCode) [$($sh.Out)] [$($sh.Err)]"
    }
    "PASS $Options ($Code) $Message"
}

$engineFile = (Get-Item -LiteralPath $Engine).FullName
$Bash = (Get-Item -LiteralPath $Bash).FullName
New-Item -ItemType Directory -Path $root | Out-Null
try {
    foreach ($dir in 'home\bin', 'home\schemas\chroma', 'project\pkg', 'project\plugins\sample', 'cli') {
        [void][IO.Directory]::CreateDirectory((Join-Path $root $dir))
    }
    # Git Bash resolves bin/engine to the same engine.exe as PowerShell.
    [IO.File]::Copy($engineFile, "$install\bin\engine.exe")
    [IO.File]::Copy("$cli\chroma.ps1", "$root\cli\chroma.ps1")
    [IO.File]::Copy("$cli\..\VERSION", "$root\VERSION")
    $sh = [IO.File]::ReadAllText("$cli\chroma.sh").Replace([string][char]13, '')
    [IO.File]::WriteAllText("$root\cli\chroma.sh", $sh, $utf8)
    $version = [IO.File]::ReadAllText("$root\VERSION").Trim()
    Assert-Parity '--version' 0 "Chroma v$version"
    Assert-Parity 'validate --help' 0 'Usage: chroma validate'
    Assert-Parity 'validate --no-schema' 1 'chroma.json not found'
    Assert-Parity 'validate --verbose' 1 'Unknown option: --verbose'
    $manifest = '{"name":"demo","mode":"static","plugins":["sample"],"build":{"scripts":["index.js"]}}'
    [IO.File]::WriteAllText("$project\chroma.json", $manifest, $utf8)
    [IO.File]::WriteAllText("$project\index.html", '<main></main>', $utf8)
    [IO.File]::WriteAllText("$project\pkg\chroma.js", '// fixture', $utf8)
    Assert-Parity 'validate --no-schema' 1 'build.scripts entry not found: index.js'
    [IO.File]::WriteAllText("$project\index.js", '// fixture', $utf8)
    Assert-Parity 'validate --no-schema' 0 'plugins/sample/ has no chroma.plugin.json'
    [IO.File]::WriteAllText("$project\plugins\sample\chroma.plugin.json", '{}', $utf8)
    $schema = "$install\schemas\chroma\chroma.schema.json"
    [IO.File]::WriteAllText($schema, '{"type":"object","required":["name","mode"]}', $utf8)
    Assert-Parity 'validate' 0 'Validation passed (schema + structure)'
    $hostSchema = '{"type":"object","required":["name","mode"],"additionalProperties":false,"properties":{"name":{"type":"string"},"mode":{"type":"string"},"entry":{"type":"string"},"build":{"type":"object"},"hosts":{"type":"object","additionalProperties":{"type":"object"}}}}'
    if ($ManifestSchema) { $hostSchema = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $ManifestSchema).Path) }
    [IO.File]::WriteAllText($schema, $hostSchema, $utf8)
    $hostManifest = '{"hosts":{"olimpo":{"port":9180,"mode":"dynamic","entry":"deploy.html","outDir":"release","hash":true,"fallback":"shell.html"}},"name":"demo","mode":"static","entry":"index.html","build":{"scripts":["index.js"]}}'
    [IO.File]::WriteAllText("$project\chroma.json", $hostManifest, $utf8)
    Assert-Parity 'validate' 0 'Validation passed (schema + structure)' -NoWarnings
    $unknownManifest = '{"name":"demo","mode":"static","entry":"index.html","olimpo":{"port":9180}}'
    [IO.File]::WriteAllText("$project\chroma.json", $unknownManifest, $utf8)
    Assert-Parity 'validate' 1 'failed JSON Schema validation'
    [IO.File]::WriteAllText($schema, '{"type":"object","required":["missingKey"]}', $utf8)
    Assert-Parity 'validate' 1 'failed JSON Schema validation'
    Assert-Parity 'validate --strict --no-schema' 0 'Validation passed (structure)'
    [IO.File]::WriteAllText("$project\package.json", '{"dependencies":{"fixture":"1"}}', $utf8)
    Assert-Parity 'validate --no-schema' 0 'package.json declares dependencies'
    Assert-Parity 'validate --strict --no-schema' 1 '--strict: 1 leftover(s)'
    Assert-Parity 'validate --no-schema --strict' 1 '--strict: 1 leftover(s)'
} finally {
    if ((Get-Item -LiteralPath $root).FullName -eq $root -and
        !((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
