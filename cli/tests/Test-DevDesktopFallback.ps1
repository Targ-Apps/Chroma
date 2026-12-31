# Mock only process discovery and launch so the Windows dispatch can run without an engine or Desktop install.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('chroma-dev-desktop-' + [guid]::NewGuid().ToString('N'))
$project = Join-Path $root 'project'
$oldHome = $env:CHROMA_HOME
$oldLocation = Get-Location
try {
    [void][IO.Directory]::CreateDirectory($project)
    $env:CHROMA_HOME = $root
    $engineMarker = Join-Path $root 'engine.exe'
    Set-Content -LiteralPath $engineMarker -Value 'mock' -Encoding ASCII
    . (Join-Path $PSScriptRoot '..\chroma.ps1') --version | Out-Null
    $script:ChromaEngineBin = $engineMarker
    $script:WarningMessage = ''
    $script:DesktopPath = $null
    $script:DesktopLaunched = $false
    $script:EngineArguments = @()

    function Warn($message) { $script:WarningMessage = $message }
    function Resolve-DesktopBin { return $script:DesktopPath }
    function Invoke-ChromaEngineDev {
        param([string]$Port, [string]$ReloadArg)
        $script:EngineArguments = @('dev', '--port', $Port, '--dir', '.', $ReloadArg)
    }
    function Launch-DevWithDesktop {
        param([string]$Port, $Cfg, [string]$DesktopBin)
        if ($DesktopBin -cne $script:DesktopPath) { throw 'Wrong Desktop executable.' }
        $script:DesktopLaunched = $true
    }

    foreach ($template in 'dynamic', 'standard') {
        $configPath = Join-Path $PSScriptRoot "..\examples\$template\chroma.json"
        Copy-Item -LiteralPath $configPath -Destination (Join-Path $project 'chroma.json')
        Set-Location -LiteralPath $project
        $script:WarningMessage = ''
        $script:DesktopPath = $null
        $script:DesktopLaunched = $false
        $script:EngineArguments = @()
        Invoke-ChromaDev -Arguments @()
        if ($script:EngineArguments -notcontains 'dev' -or
            $script:WarningMessage -notlike '*Serving in the browser*' -or $script:DesktopLaunched) {
            throw "$template did not fall back to browser dev without Desktop."
        }
        Write-Output "PASS $template starts browser dev when Desktop is absent"
    }

    $script:DesktopPath = Join-Path $root 'chroma-desktop.exe'
    $script:EngineArguments = @()
    Invoke-ChromaDev -Arguments @()
    if (!$script:DesktopLaunched -or $script:EngineArguments.Count) {
        throw 'Installed Desktop did not open develop mode.'
    }
    Write-Output 'PASS installed Desktop opens develop mode'

    $script:DesktopLaunched = $false
    $script:EngineArguments = @()
    $script:WarningMessage = ''
    Invoke-ChromaDev -Arguments @('--no-desktop')
    if ($script:DesktopLaunched -or $script:EngineArguments -notcontains 'dev' -or $script:WarningMessage) {
        throw '--no-desktop did not force browser mode cleanly.'
    }
    Write-Output 'PASS --no-desktop forces browser mode'
} finally {
    Set-Location -LiteralPath $oldLocation
    if ($null -eq $oldHome) { Remove-Item Env:CHROMA_HOME -ErrorAction SilentlyContinue }
    else { $env:CHROMA_HOME = $oldHome }
    if ((Test-Path -LiteralPath $root) -and (Get-Item -LiteralPath $root).FullName -eq $root -and
        !((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
