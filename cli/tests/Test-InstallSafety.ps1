# Exercise Windows install guards using a minimal package in a temporary directory.
$ErrorActionPreference = 'Stop'
$previousHome = $env:CHROMA_HOME
$previousPath = $env:Path
$root = Join-Path ([IO.Path]::GetTempPath()) ('chroma-install-safety-' + [guid]::NewGuid().ToString('N'))
$package = Join-Path $root 'package'
$install = Join-Path $root 'home'
$cli = Join-Path $package 'chroma.ps1'
$engineRel = 'engine-server/engine-windows-x64.exe'
$wasmRel = 'pkg/chroma_bg.wasm'

function Assert-PreviousInstall {
    if (!(Test-Path -LiteralPath (Join-Path $install '.chroma-install') -PathType Leaf) -or
        [IO.File]::ReadAllText((Join-Path $install 'bin/engine.exe')).Trim() -cne 'old-engine') {
        throw 'The previous installation changed or stopped working.'
    }
    $version = & powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File (Join-Path $install 'bin/chroma.ps1') --version
    if ($LASTEXITCODE -or $version -notcontains 'Chroma v0.0.0-old') { throw 'The previous chroma --version command no longer works.' }
}

try {
    foreach ($directory in 'pkg', 'engine-server', 'examples/static', 'examples/dynamic', 'examples/standard', 'bin') {
        [void][IO.Directory]::CreateDirectory((Join-Path $package $directory))
    }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\chroma.ps1') -Destination $cli
    Set-Content -LiteralPath (Join-Path $package 'VERSION') -Value '0.0.0-test' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $package 'pkg/chroma.js') -Value 'export default {}' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $package $wasmRel) -Value 'test-wasm' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $package 'examples/static/chroma.json') -Value '{}' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $package $engineRel) -Value 'new-engine' -Encoding ASCII
    $engineHash = (Get-FileHash -LiteralPath (Join-Path $package $engineRel) -Algorithm SHA256).Hash
    $wasmHash = (Get-FileHash -LiteralPath (Join-Path $package $wasmRel) -Algorithm SHA256).Hash
    $manifest = @("$engineHash  $engineRel", "$wasmHash  $wasmRel")
    Set-Content -LiteralPath (Join-Path $package 'SHA256SUMS') -Value $manifest -Encoding ASCII

    [void][IO.Directory]::CreateDirectory((Join-Path $install 'bin'))
    Set-Content -LiteralPath (Join-Path $install '.chroma-install') -Value 'Chroma' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $install 'VERSION') -Value '0.0.0-old' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $install 'bin/engine.exe') -Value 'old-engine' -Encoding ASCII
    Copy-Item -LiteralPath $cli -Destination (Join-Path $install 'bin/chroma.ps1')

    # The guard must protect even a home with a previous Chroma marker.
    # Keep the real profile out of scope if this regresses.
    $env:CHROMA_HOME = $install
    $guard = Join-Path $root 'check-home.ps1'
    @'
Set-Variable -Scope Global -Name HOME -Value $env:CHROMA_HOME -Force -ErrorAction Stop
& (Join-Path $PSScriptRoot 'package\chroma.ps1') install --no-path
exit $LASTEXITCODE
'@ | Set-Content -LiteralPath $guard -Encoding ASCII
    $guardResult = & powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File $guard 2>&1
    if ($LASTEXITCODE -eq 0 -or !($guardResult -match 'Refusing to use a drive root or the home directory')) {
        throw 'CHROMA_HOME=$HOME guard failed.'
    }
    Assert-PreviousInstall
    Write-Output 'PASS refuses CHROMA_HOME=$HOME'

    $env:CHROMA_HOME = "$install\"
    Rename-Item -LiteralPath (Join-Path $package $engineRel) -NewName 'missing-engine.exe'
    & powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File $cli install --no-path *> $null
    if ($LASTEXITCODE -eq 0) { throw 'Package without the platform engine unexpectedly succeeded.' }
    Rename-Item -LiteralPath (Join-Path $package 'engine-server/missing-engine.exe') -NewName 'engine-windows-x64.exe'
    Assert-PreviousInstall
    Write-Output 'PASS missing engine preserves the existing install'

    Set-Content -LiteralPath (Join-Path $package 'SHA256SUMS') -Value @('0' * 64 + "  $engineRel", "$wasmHash  $wasmRel") -Encoding ASCII
    & powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File $cli install --no-path *> $null
    if ($LASTEXITCODE -eq 0) { throw 'Package with an incorrect checksum unexpectedly succeeded.' }
    Assert-PreviousInstall
    Set-Content -LiteralPath (Join-Path $package 'SHA256SUMS') -Value $manifest -Encoding ASCII
    Write-Output 'PASS invalid checksum preserves the existing install'

    function global:Copy-Item {
        [CmdletBinding()]
        param([string[]]$Path, [string]$Destination, [switch]$Recurse, [switch]$Force)
        if ($Destination -like '*\templates') { throw 'Injected copy interruption.' }
        Microsoft.PowerShell.Management\Copy-Item -Path $Path -Destination $Destination -Recurse:$Recurse -Force:$Force
    }
    try {
        & $cli install --no-path
        throw 'Injected mid-install interruption unexpectedly succeeded.'
    } catch {
        if ($_.Exception.Message -notlike '*Injected copy interruption.*') { throw }
    } finally {
        Remove-Item function:\Copy-Item -ErrorAction SilentlyContinue
    }
    Assert-PreviousInstall
    if (Get-ChildItem -LiteralPath $root -Directory -Filter '.chroma-install-*') {
        throw 'Interrupted install left a staging directory behind.'
    }
    Write-Output 'PASS interrupted install preserves the previous engine'

    $global:failActivation = $true
    function global:Move-Item {
        [CmdletBinding()]
        param([string]$LiteralPath, [string]$Destination, [switch]$Force)
        if ($global:failActivation -and $Destination -eq $env:CHROMA_HOME.TrimEnd('\') -and $LiteralPath -like '*chroma-install-*') {
            $global:failActivation = $false
            throw 'Injected activation failure.'
        }
        Microsoft.PowerShell.Management\Move-Item -LiteralPath $LiteralPath -Destination $Destination -Force:$Force
    }
    try {
        & $cli install --no-path
        throw 'Injected activation failure unexpectedly succeeded.'
    } catch {
        if ($_.Exception.Message -notlike '*Injected activation failure.*') { throw }
    } finally {
        Remove-Item function:\Move-Item -ErrorAction SilentlyContinue
    }
    Assert-PreviousInstall
    if (Get-ChildItem -LiteralPath $root -Directory -Filter '.chroma-install-*') {
        throw 'Activation failure left a staging directory behind.'
    }
    Write-Output 'PASS activation failure restores the moved installation'

    & $cli install --no-path
    if (!(Test-Path -LiteralPath (Join-Path $install '.chroma-install') -PathType Leaf) -or
        (Get-FileHash -LiteralPath (Join-Path $install 'bin/engine.exe') -Algorithm SHA256).Hash -cne $engineHash -or
        !(Test-Path -LiteralPath (Join-Path $install 'bin/chroma.cmd') -PathType Leaf) -or
        (Test-Path -LiteralPath (Join-Path $install 'modules/chroma-multiple.exe'))) {
        throw 'A valid package did not replace the previous installation completely.'
    }
    Write-Output 'PASS valid package activates in the selected directory'

    # Model the environment inherited by a new shell, without writing the registry.
    $env:Path = "$(Join-Path $install 'bin');$previousPath"
    $shell = Join-Path $root 'check-shell.ps1'
    @'
$ErrorActionPreference = 'Stop'
$bin = Join-Path $env:CHROMA_HOME 'bin'
if ((Get-Command chroma.cmd).Source -ne (Join-Path $bin 'chroma.cmd')) { throw 'Unexpected shim location.' }
if ((chroma.cmd --version) -notcontains 'Chroma v0.0.0-test') { throw 'Wrong installed version.' }
'@ | Set-Content -LiteralPath $shell -Encoding ASCII
    & powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $shell
    if ($LASTEXITCODE) { throw 'New shell failed to resolve the selected installation.' }
    Write-Output 'PASS new shell uses the custom installation'
} finally {
    $env:CHROMA_HOME = $previousHome
    $env:Path = $previousPath
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
