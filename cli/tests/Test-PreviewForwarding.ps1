$ErrorActionPreference = 'Stop'
$testRoot = Split-Path -Parent $PSScriptRoot
$source = Join-Path $testRoot 'chroma.ps1'
$tokens = $null
$parseErrors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($source, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count) { throw "Could not parse chroma.ps1: $($parseErrors[0].Message)" }
$function = $ast.Find({ param($node) $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Invoke-ChromaPreview' }, $true)
if (-not $function) { throw 'Invoke-ChromaPreview was not found.' }

$root = Join-Path ([IO.Path]::GetTempPath()) ("chroma preview args " + [guid]::NewGuid().ToString('N'))
$app = Join-Path $root 'app'
$engine = Join-Path $root 'engine.ps1'
$argsFile = Join-Path $root 'args.txt'
$previousLocation = Get-Location
$previousArgsFile = $env:CHROMA_PREVIEW_ARGS_FILE
$previousReload = $env:CHROMA_DEV_RELOAD
try {
    New-Item -ItemType Directory -Path $app -Force | Out-Null
    [IO.File]::WriteAllText((Join-Path $app 'chroma.json'), '{}')
    [IO.File]::WriteAllText($engine, @'
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$EngineArgs)
[IO.File]::WriteAllLines($env:CHROMA_PREVIEW_ARGS_FILE, $EngineArgs, [Text.UTF8Encoding]::new($false))
$global:LASTEXITCODE = 0
'@)
    $env:CHROMA_PREVIEW_ARGS_FILE = $argsFile
    $ChromaEngineBin = $engine
    function Fail([string]$Message) { throw $Message }
    . ([scriptblock]::Create($function.Extent.Text))
    Set-Location -LiteralPath $app
    Invoke-ChromaPreview -Arguments @('--spa', '--port', '4173', '--dir', 'dist', '--host', '127.0.0.1')
    $actual = @(Get-Content -LiteralPath $argsFile)
    $expected = @('preview', '--spa', '--port', '4173', '--dir', 'dist', '--host', '127.0.0.1')
    if (($expected -join [char]0) -cne ($actual -join [char]0)) {
        throw "Expected engine args [$($expected -join ' ')], got [$($actual -join ' ')]"
    }
    'PASS PowerShell preview forwards --spa and preview options'
} finally {
    Set-Location $previousLocation
    if ($null -eq $previousArgsFile) { Remove-Item Env:CHROMA_PREVIEW_ARGS_FILE -ErrorAction SilentlyContinue }
    else { $env:CHROMA_PREVIEW_ARGS_FILE = $previousArgsFile }
    if ($null -eq $previousReload) { Remove-Item Env:CHROMA_DEV_RELOAD -ErrorAction SilentlyContinue }
    else { $env:CHROMA_DEV_RELOAD = $previousReload }
    if ((Test-Path -LiteralPath $root) -and (Get-Item -LiteralPath $root).FullName -eq $root -and
        !((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
