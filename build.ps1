#requires -Version 5.1
[CmdletBinding()]
param([switch]$CheckOnly)

$ErrorActionPreference = 'Stop'
$sourceRoot = [IO.Path]::GetFullPath($PSScriptRoot)
$workspaceRoot = [IO.Path]::GetDirectoryName($sourceRoot)
$buildRoot = Join-Path $workspaceRoot '.chroma-local-build'
$targetRoot = Join-Path $buildRoot 'target\chroma-wasm'
$cargoHome = Join-Path $buildRoot 'cargo-home'
$tempRoot = Join-Path $buildRoot 'tmp'
$wasmCache = Join-Path $buildRoot 'wasm-pack-cache'
$packageRoot = Join-Path $sourceRoot 'pkg'

function Assert-LocalPath([string]$Path) {
    $full = [IO.Path]::GetFullPath($Path)
    if (-not $full.StartsWith($workspaceRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Build paths must stay in this local workspace.' }
    $probe = $full
    while ($probe -and $probe.Length -ge $workspaceRoot.Length) {
        if ((Test-Path -LiteralPath $probe) -and ((Get-Item -LiteralPath $probe -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw ('Redirected build path is not allowed: ' + $probe)
        }
        $probe = [IO.Path]::GetDirectoryName($probe)
    }
    return $full
}

foreach ($path in @($sourceRoot, $buildRoot, $targetRoot, $cargoHome, $tempRoot, $wasmCache, $packageRoot)) { [void](Assert-LocalPath $path) }
$wasmPack = Get-Command wasm-pack.exe -ErrorAction SilentlyContinue
$candidates = @()
if ($env:CHROMA_ENGINE_BIN) { $candidates += $env:CHROMA_ENGINE_BIN }
$candidates += (Join-Path $workspaceRoot '.chroma-local-build\target\chroma-server\release\engine.exe')
$candidates += (Join-Path $workspaceRoot 'Chroma-Server\target\release\engine.exe')
$candidates += (Join-Path $sourceRoot 'cli\engine-server\engine.exe')
$engine = $null
foreach ($candidate in $candidates) {
    $candidate = Assert-LocalPath $candidate
    if (Test-Path -LiteralPath $candidate) { $engine = $candidate; break }
}
if ($CheckOnly) {
    [pscustomobject]@{WasmPackAvailable=[bool]$wasmPack;EngineAvailable=[bool]$engine;Package=$packageRoot;Offline=$true;Compiled=$false}
    return
}
if (-not $wasmPack -or -not $engine) { throw 'Existing wasm-pack/Rust/WASM tools and a local Windows engine.exe are required. No software is installed automatically.' }
$environment = @{}
foreach ($name in @('CARGO_HOME', 'CARGO_TARGET_DIR', 'CARGO_NET_OFFLINE', 'WASM_PACK_CACHE', 'TEMP', 'TMP')) {
    $environment[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
try {
    foreach ($directory in @($cargoHome, $targetRoot, $tempRoot, $wasmCache)) { [void][IO.Directory]::CreateDirectory($directory) }
    $env:CARGO_HOME = $cargoHome
    $env:CARGO_TARGET_DIR = $targetRoot
    $env:CARGO_NET_OFFLINE = 'true'
    $env:WASM_PACK_CACHE = $wasmCache
    $env:TEMP = $tempRoot
    $env:TMP = $tempRoot
    Push-Location $sourceRoot
    try {
        $previousNativePreference = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & $wasmPack.Source build --target web --release --mode no-install --no-opt
            $wasmExitCode = $LASTEXITCODE
        } finally { $ErrorActionPreference = $previousNativePreference }
        if ($wasmExitCode -ne 0) { throw 'WASM build failed. Matching tools and dependencies must already be available offline.' }
        $loader = Join-Path $packageRoot 'chroma.js'
        $text = [IO.File]::ReadAllText($loader)
        [IO.File]::WriteAllText($loader, ($text + [Environment]::NewLine + 'await __wbg_init();' + [Environment]::NewLine), [Text.UTF8Encoding]::new($false))
        $previousNativePreference = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & $engine minify $loader --out $loader
            $minifyExitCode = $LASTEXITCODE
        } finally { $ErrorActionPreference = $previousNativePreference }
        if ($minifyExitCode -ne 0) { throw 'The local engine could not minify chroma.js.' }
    } finally { Pop-Location }
    $destinations = @()
    if (Test-Path -LiteralPath (Join-Path $sourceRoot 'cli')) { $destinations += (Join-Path $sourceRoot 'cli\pkg') }
    if (Test-Path -LiteralPath (Join-Path $workspaceRoot 'Chroma-CLI')) { $destinations += (Join-Path $workspaceRoot 'Chroma-CLI\pkg') }
    foreach ($destination in $destinations) {
        $destination = Assert-LocalPath $destination
        [void][IO.Directory]::CreateDirectory($destination)
        foreach ($file in Get-ChildItem -LiteralPath $packageRoot -File) {
            if ($file.Name -eq '.gitignore' -or $file.Name -like '.env*') { continue }
            Copy-Item -LiteralPath $file.FullName -Destination $destination -Force
        }
    }
    Write-Output ('WASM package ready: ' + $packageRoot)
} finally {
    foreach ($name in $environment.Keys) { [Environment]::SetEnvironmentVariable($name, $environment[$name], 'Process') }
}
