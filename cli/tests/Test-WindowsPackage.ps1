#requires -Version 5.1
# Run only on a trusted package created by cli/scripts/build-chroma-cli.ps1.
param([Parameter(Mandatory)] [string]$Archive)
$ErrorActionPreference = 'Stop'
$zip = Get-Item -LiteralPath $Archive
$sha = (Get-FileHash -LiteralPath $zip.FullName -Algorithm SHA256).Hash
if ((Get-Content -LiteralPath "$($zip.DirectoryName)\SHA256SUMS") -notcontains "$sha  $($zip.Name)") {
    throw 'Release ZIP checksum does not match.'
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archiveReader = [IO.Compression.ZipFile]::OpenRead($zip.FullName)
try {
    if ($archiveReader.Entries | Where-Object FullName -Match '(^|[\\/])chroma-desktop(\.exe)?$') {
        throw 'The CLI package must not contain a Chroma Desktop executable.'
    }
} finally { $archiveReader.Dispose() }
$oldPath = $env:Path
$oldHome = $env:CHROMA_HOME
$oldSchemas = $env:CHROMA_SCHEMAS
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$root = Join-Path ([IO.Path]::GetTempPath()) ("chroma package " + [guid]::NewGuid().ToString('N'))
$source = Join-Path $root 'extracted'
$install = Join-Path $root 'test home'
$shell = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"

function Test-Install([int]$ExitCode, [string]$Message) {
    $text = & $shell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$source\chroma.ps1" install --no-path
    if ($LASTEXITCODE -ne $ExitCode -or !(($text -join ' ').Contains($Message))) {
        throw "Expected $ExitCode and '$Message' from install. Output was $text"
    }
    if ($userPath -cne [Environment]::GetEnvironmentVariable('Path', 'User')) { throw 'User PATH changed.' }
    "PASS install ($ExitCode) $Message"
}

New-Item -ItemType Directory -Path $root | Out-Null
try {
    [IO.Compression.ZipFile]::ExtractToDirectory($zip.FullName, $source)
    $manifest = Get-Content -LiteralPath "$source\SHA256SUMS"
    $bundled = @(Get-ChildItem -LiteralPath "$source\engine-server" -Filter 'engine-windows-*.exe' -File)
    if ($bundled.Count -ne 1) { throw 'Expected one Windows engine.' }
    $name = $bundled[0].Name
    $engineHash = (Get-FileHash -LiteralPath $bundled[0].FullName).Hash
    $wasmHash = (Get-FileHash -LiteralPath "$source\pkg\chroma_bg.wasm").Hash
    if ($manifest -notcontains "$engineHash  engine-server/$name" -or $manifest -notcontains "$wasmHash  pkg/chroma_bg.wasm") {
        throw 'Unexpected or missing native or WASM hash.'
    }
    # Simulate a release unzipped inside a different source checkout.
    [IO.File]::WriteAllText("$root\Cargo.toml", '[workspace]')
    [IO.File]::WriteAllText("$root\VERSION", '0.0.0')
    $env:CHROMA_HOME = $install
    $env:CHROMA_SCHEMAS = $null
    $env:Path = "$env:SystemRoot\System32;$env:SystemRoot\System32\WindowsPowerShell\v1.0"
    if (Get-Command node.exe, cargo.exe, rustc.exe, wasm-pack.exe -ErrorAction SilentlyContinue) {
        throw 'Unexpected toolchain on test PATH.'
    }
    $version = [IO.File]::ReadAllText("$source\VERSION").Trim()
    Test-Install 0 "Chroma v$version"
    $shim = "$install\bin\chroma.cmd"
    $actual = & $shim --version
    if ($LASTEXITCODE -or $actual -cne "Chroma v$version") { throw 'Wrong CLI version.' }
    if ((Get-FileHash -LiteralPath "$install\bin\engine.exe").Hash -ne $engineHash) { throw 'Wrong installed engine.' }
    Push-Location -LiteralPath $root
    try {
        & $shim new demo
        if ($LASTEXITCODE) { throw 'chroma new failed.' }
        Set-Location -LiteralPath "$root\demo"
        & $shim validate --strict
        if ($LASTEXITCODE) { throw 'chroma validate failed.' }
        & $shim build
        if ($LASTEXITCODE -or !(Test-Path -LiteralPath 'dist\index.html' -PathType Leaf)) { throw 'chroma build failed.' }
        'PASS installed new, validate and build without Node or Rust'
    } finally { Pop-Location }

    [IO.File]::WriteAllText("$install\preserve.txt", 'data')
    Test-Install 0 "Chroma v$version"
    Rename-Item -LiteralPath "$source\pkg" -NewName 'missing-runtime'
    Test-Install 1 'Incomplete CLI package: pkg/chroma.js'
    Rename-Item -LiteralPath "$source\missing-runtime" -NewName 'pkg'
    $checksums = "$source\SHA256SUMS"
    $manifest | Where-Object { $_ -notlike '*pkg/chroma_bg.wasm' } | Set-Content -LiteralPath $checksums -Encoding ASCII
    Test-Install 1 'missing checksum for pkg/chroma_bg.wasm'
    $manifest | Set-Content -LiteralPath $checksums -Encoding ASCII
    $engineDir = "$source\engine-server"
    Rename-Item -LiteralPath "$engineDir\$name" -NewName 'unavailable'
    Test-Install 1 'This platform is not included'
    Rename-Item -LiteralPath "$engineDir\unavailable" -NewName $name
    [IO.File]::AppendAllText("$engineDir\$name", 'changed')
    Test-Install 1 'SHA-256 mismatch'
    if ((Get-FileHash -LiteralPath "$install\bin\engine.exe").Hash -ne $engineHash -or
        [IO.File]::ReadAllText("$install\preserve.txt") -cne 'data') { throw 'Existing installation changed.' }
    'PASS existing installation preserved'
} finally {
    $env:Path = $oldPath
    $env:CHROMA_HOME = $oldHome
    $env:CHROMA_SCHEMAS = $oldSchemas
    if ((Get-Item -LiteralPath $root).FullName -eq $root -and
        !((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
