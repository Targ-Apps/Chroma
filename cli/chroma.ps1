# Chroma CLI (Windows) — provisions the toolchain and scaffolds/builds
# Chroma apps. Run `.\chroma.ps1 install` once from a checkout of the repo;
# afterwards the `chroma` command is available system-wide.
#
# If Windows blocks script execution, run first:
#   Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass

# Use the native CLI arguments so PowerShell cannot consume options as common
# parameters (for example, -v and --verbose). Keep the named PowerShell form.
$Command = 'help'
[string[]]$Rest = @()
if ($args.Count) {
    $offset = if ($args[0] -eq '-Command' -and $args.Count -gt 1) { 1 } else { 0 }
    $Command = $args[$offset]
    $offset++
    if ($offset -eq 2 -and $args.Count -gt 2 -and $args[2] -eq '-Rest') { $offset++ }
    if ($args.Count -eq ($offset + 1)) {
        $Rest = $args[$offset]
    } elseif ($args.Count -gt $offset) {
        $Rest = $args[$offset..($args.Count - 1)]
    }
}

$ErrorActionPreference = "Stop"

# ── Path resolution ──────────────────────────────────────────────────────────
$CliDir = $PSScriptRoot
$RepoDir = Split-Path $CliDir -Parent

$ChromaHome = if ($env:CHROMA_HOME) { $env:CHROMA_HOME } else { Join-Path $HOME ".chroma" }
$ChromaBin = Join-Path $ChromaHome "bin"
$ChromaTemplates = Join-Path $ChromaHome "templates"
$ChromaPlugins = Join-Path $ChromaHome "plugins"
$ChromaModules = Join-Path $ChromaHome "modules"
$ChromaEngineSrc = Join-Path $ChromaHome "engine-src"
$ChromaEngineBin = Join-Path $ChromaBin "engine.exe"
$ChromaDesktopBin = Join-Path $ChromaBin "chroma-desktop.exe"
$WorkspaceRoot = Split-Path $CliDir -Parent

# ── Output ───────────────────────────────────────────────────────────────────
function Info($msg) { Write-Host "-> $msg" -ForegroundColor Cyan }
function Ok($msg)   { Write-Host "OK $msg" -ForegroundColor Green }
function Warn($msg) { Write-Host "!! $msg" -ForegroundColor Yellow }
function Err($msg)  { Write-Host "XX $msg" -ForegroundColor Red }
function Fail($msg) { Err $msg; exit 1 }

# Canonical version: Chroma/VERSION (monorepo), CLI_DIR/VERSION (standalone
# package), or $CHROMA_HOME/VERSION after `chroma install`.
function Get-ChromaVersionRaw {
    $candidates = @(
        (Join-Path $CliDir "VERSION"),
        (Join-Path $RepoDir "VERSION"),
        (Join-Path $ChromaHome "VERSION")
    )
    foreach ($f in $candidates) {
        if (Test-Path $f) {
            return (Get-Content -Path $f -Raw).Trim()
        }
    }
    return "unknown"
}

function Get-ChromaVersionString {
    return "Chroma v$(Get-ChromaVersionRaw)"
}

function Show-ChromaVersion { Write-Host (Get-ChromaVersionString) }

function Show-ChromaStartup {
    Write-Host (Get-ChromaVersionString) -ForegroundColor DarkGray
}

function Install-VersionFile {
    $versionSrc = $null
    foreach ($candidate in @((Join-Path $CliDir "VERSION"), (Join-Path $RepoDir "VERSION"))) {
        if (Test-Path $candidate) { $versionSrc = $candidate; break }
    }
    if ($versionSrc) {
        Copy-Item -Force $versionSrc (Join-Path $ChromaHome "VERSION")
    }
}

function Test-ChromaHelpColor {
    if ($env:CHROMA_NO_COLOR -or $env:NO_COLOR) { return $false }
    try { return -not [Console]::IsOutputRedirected } catch { return $Host.UI.SupportsVirtualTerminal }
}

function Write-HelpRule {
    if (Test-ChromaHelpColor) { Write-Host '────────────────────────────────────────────────────────' -ForegroundColor DarkGray }
    else { Write-Host '----------------------------------------' }
}

function Write-HelpSection($title) {
    if (Test-ChromaHelpColor) { Write-Host "`n│ $title │" -ForegroundColor DarkGray }
    else { Write-Host "`n[$title]" }
}

function Write-HelpCmd($sig) {
    if (Test-ChromaHelpColor) { Write-Host "`n  $sig" -ForegroundColor Cyan }
    else { Write-Host "`n  $sig" }
}

function Write-HelpBody($text) {
    if (Test-ChromaHelpColor) { Write-Host "      $text" -ForegroundColor DarkGray }
    else { Write-Host "      $text" }
}

function Write-HelpKv($key, $value) {
    if (Test-ChromaHelpColor) {
        Write-Host -NoNewline "      $key" -ForegroundColor White
        Write-Host ": $value"
    } else {
        Write-Host "      ${key}: $value"
    }
}

function Show-Usage {
    $ver = Get-ChromaVersionRaw
    if (Test-ChromaHelpColor) {
        Write-Host -NoNewline 'chroma ' -ForegroundColor Cyan
        Write-Host "— CLI for the Chroma WASM engine  (v$ver)"
    } else {
        Write-Host "chroma — CLI for the Chroma WASM engine (v$ver)"
    }
    Write-HelpBody 'Run chroma <command> [options] inside an app directory unless noted.'
    Write-HelpRule

    Write-HelpSection 'USAGE'
    Write-HelpCmd 'chroma <command> [options]'
    Write-HelpKv 'Tip' 'Pipe to a file — colors are omitted when stdout is redirected'

    Write-HelpSection 'COMMANDS'

    Write-HelpCmd 'install [--no-rebase-root] [--no-path]'
    Write-HelpBody 'Provision CHROMA_HOME: engine.exe, templates, pkg\, plugins, chroma on PATH.'
    Write-HelpKv 'When' 'First setup, after upgrading Chroma, or to fix a broken install'
    Write-HelpKv 'Why' 'new, dev, and build expect $env:CHROMA_HOME\bin (run: .\cli\chroma.ps1 install)'
    Write-HelpKv 'Default' 'Source installs reset CHROMA_HOME. Windows packages update bundled components in place.'
    Write-HelpKv '--no-path' 'Do not change the user PATH. Run bin\chroma.cmd directly.'
    Write-HelpKv 'Flag' '--no-rebase-root — update in place without deleting CHROMA_HOME first'

    Write-HelpCmd 'new <name> [--template static|dynamic|standard]'
    Write-HelpBody 'Scaffold .\<name> from a template (default: static).'
    Write-HelpKv 'When' 'Starting a project; templates set mode, plugins, and desktop dev defaults'
    Write-HelpKv 'Example' 'chroma new my-app --template dynamic'

    Write-HelpCmd 'recreate [path] [--template static|dynamic|standard] [--dry-run]'
    Write-HelpBody 'Restore the Chroma files a project is missing: pkg/, chroma.json, jsconfig.json, chroma-fs.json and listed runtime plugins.'
    Write-HelpKv 'When' 'A project has no pkg/ or chroma.json (fresh clone, deploy target, copied sources)'
    Write-HelpKv 'Why' 'Copies only what is absent from the installed templates; never overwrites or deletes anything'
    Write-HelpKv 'Flag' '--dry-run - list what would be created without writing'
    Write-HelpKv 'Example' 'chroma recreate ..\my-site --dry-run'

    Write-HelpCmd 'dev [--port <n>] [--no-desktop] [--static] [--no-reload | --reload]'
    Write-HelpBody 'Serve the project root with the engine dev server (needs chroma.json).'
    Write-HelpKv 'When' 'Day-to-day editing; default port from chroma.json or 4173'
    Write-HelpKv 'Why' 'Serves sources as ES modules; browser dev uses live reload'
    Write-HelpKv 'Plugins' 'Build plugins listed in chroma.json (chroma-mdx, chroma-blog, ...) compile .mdx on request and regenerate their files on change'
    Write-HelpKv 'Live reload' 'Full page refresh on source changes; off for Chroma Desktop develop'
    Write-HelpKv '--no-desktop' 'Browser only when dev.desktop is true'
    Write-HelpKv '--static' 'Same as chroma preview — run chroma build first'

    Write-HelpCmd 'preview [--port <n>] [--dir <path>] [--host <ip>]'
    Write-HelpBody 'Serve the build output (outDir) like a static host — no hot reload, no injection.'
    Write-HelpKv 'When' 'After chroma build; smoke-test dist\ before deploy'
    Write-HelpKv 'Why' 'Correct MIME types; same files a static host would serve'
    Write-HelpKv 'Alias' 'serve'

    Write-HelpCmd 'test'
    Write-HelpBody 'Run the project tests (*.test.js, *.test.mjs, *.test.chr) in headless Firefox; exit code 0 passed, 1 failed, 2 could not run.'
    Write-HelpCmd 'build'
    Write-HelpBody 'Compile and package into chroma.json outDir (default dist\; wiped each run).'
    Write-HelpKv 'When' 'Before deploy, preview, or Desktop zip import'
    Write-HelpKv 'Needs' 'Only the chroma CLI: no Node, no npm, no node_modules'

    Write-HelpCmd 'lint --project [dir] [--json]'
    Write-HelpBody 'Run the bundled project, plugin and .chr syntax rules.'
    Write-HelpKv 'Needs' 'Node.js 20 or newer; no npm or npx'

    Write-HelpCmd 'validate [--strict] [--no-schema]'
    Write-HelpBody 'Check chroma.json, chroma-fs.json, plugins and build scripts.'
    Write-HelpKv '--strict' 'Fail on Node/npm leftovers.'
    Write-HelpKv '--no-schema' 'Run structural checks without a JSON Schema catalog.'
    Write-HelpKv 'When' 'Before dev or build'

    Write-HelpCmd 'add <lib-id> [--list] [--force] [--dry-run] [--registry <path>]'
    Write-HelpBody 'Vendor a legacy UMD/CDN library. See chroma add --help.'
    Write-HelpKv 'When' 'Not for first-party plugins (use install + new)'

    Write-HelpCmd 'multiple <install|new|run|build|path|version> [args]'
    Write-HelpBody 'Native desktop and Android apps with Chroma-Multiple (Rust + Godot).'
    Write-HelpKv 'Start' 'chroma multiple install; chroma multiple new my-app; chroma multiple run my-app'
    Write-HelpKv 'More' 'chroma multiple help'

    Write-HelpCmd 'help | --help | -h'
    Write-HelpBody 'Show this help.'

    Write-HelpCmd '--version | -v'
    Write-HelpBody 'Print CLI version only.'

    Write-HelpSection 'TEMPLATES'
    Write-HelpCmd 'static'
    Write-HelpBody 'Flat HTML/JS; WASM inlined into chroma.js.'
    Write-HelpCmd 'dynamic'
    Write-HelpBody 'ES modules; bundled by the Chroma compiler; optional engine.rebuildWasm.'
    Write-HelpCmd 'standard'
    Write-HelpBody 'Dynamic plus Chroma-Fs demo; dev.desktop default on.'
    Write-HelpBody 'All templates vendor pkg\. dev/preview/build use $env:CHROMA_HOME\bin\engine.exe — no package.json, no node_modules, no build scripts in the project.'

    Write-HelpSection 'ENVIRONMENT'
    Write-HelpCmd 'CHROMA_HOME'
    Write-HelpBody 'Install root (default $HOME\.chroma): bin\, engine-src\, templates\, plugins\.'
    Write-HelpCmd 'CHROMA_DEV_RELOAD'
    Write-HelpBody '1 enables live reload for browser dev; 0 disables (Desktop develop).'
    Write-HelpCmd 'NO_COLOR | CHROMA_NO_COLOR'
    Write-HelpBody 'Disables color in help output when set.'

    Write-HelpSection 'EXIT STATUS'
    Write-HelpBody '0 on success; 1 on usage errors (missing chroma.json, invalid template, etc.).'
    Write-Host ''
}

function Resolve-ChromaFsSrc {
    foreach ($candidate in @(
        (Join-Path $WorkspaceRoot "Chroma-Fs"),
        (Join-Path $RepoDir "Chroma-Fs"),
        (Join-Path $CliDir "..\Chroma-Fs")
    )) {
        if (Test-Path (Join-Path $candidate "package.json")) {
            return $candidate
        }
    }
    return $null
}

function Resolve-PluginSrc {
    param([string]$Plugin)
    $topLevel = switch ($Plugin) {
        "chroma-style" { Join-Path $WorkspaceRoot "Chroma-Style" }
        "chroma-router" { Join-Path $WorkspaceRoot "Chroma-Router" }
        "chroma-t2t" { Join-Path $WorkspaceRoot "Chroma-t2t" }
        default { $null }
    }
    if ($topLevel -and (Test-Path (Join-Path $topLevel "chroma.plugin.json"))) {
        return $topLevel
    }
    $bundled = Join-Path $CliDir "plugins/$Plugin"
    if (Test-Path $bundled) { return $bundled }
    return $null
}

function Install-Plugins {
    New-Item -ItemType Directory -Force -Path $ChromaPlugins | Out-Null
    $fsSrc = Resolve-ChromaFsSrc
    if ($fsSrc -and (Test-Path (Join-Path $fsSrc "dist"))) {
        $dest = Join-Path $ChromaPlugins "chroma-fs"
        if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        Copy-Item -Force (Join-Path $fsSrc "package.json") $dest
        Copy-Item -Recurse -Force (Join-Path $fsSrc "dist/*") $dest
        Ok "Chroma-Fs plugin ready at $dest"
    } elseif (Test-Path (Join-Path $CliDir "plugins/chroma-fs")) {
        $dest = Join-Path $ChromaPlugins "chroma-fs"
        if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
        Copy-Item -Recurse -Force (Join-Path $CliDir "plugins/chroma-fs") $dest
        Ok "Chroma-Fs plugin copied from $(Join-Path $CliDir 'plugins/chroma-fs')"
    } else {
        Warn "Chroma-Fs build not found — plugin install skipped."
    }

    foreach ($plugin in @("chroma-style", "chroma-router", "chroma-t2t")) {
        $src = Resolve-PluginSrc $plugin
        if ($src) {
            $dest = Join-Path $ChromaPlugins $plugin
            if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
            Copy-Item -Recurse -Force $src $dest
            Ok "$plugin copied from $src"
        }
    }
}

function Install-Desktop {
    $desktopDir = $null
    foreach ($candidate in @(
        (Join-Path $WorkspaceRoot "Chroma-Desktop"),
        (Join-Path $RepoDir "Chroma-Desktop"),
        (Join-Path $CliDir "..\Chroma-Desktop")
    )) {
        if (Test-Path (Join-Path $candidate "Cargo.toml")) {
            $desktopDir = $candidate
            break
        }
    }

    if ($desktopDir) {
        Info "Building Chroma Desktop for develop mode..."
        Push-Location $desktopDir
        try {
            cargo build -q 2>$null
        } catch {
            Pop-Location
            Warn "Chroma Desktop build failed — develop mode will require a manual build."
            return
        }
        Pop-Location
        $built = Join-Path $desktopDir "target/debug/chroma-desktop.exe"
        if (Test-Path $built) {
            Copy-Item -Force $built $ChromaDesktopBin
            Ok "chroma-desktop ready at $ChromaDesktopBin"
            return
        }
        Warn "Chroma Desktop build failed — develop mode will require a manual build."
    } elseif (Test-Path (Join-Path $CliDir "desktop/chroma-desktop.exe")) {
        Copy-Item -Force (Join-Path $CliDir "desktop/chroma-desktop.exe") $ChromaDesktopBin
        Ok "chroma-desktop ready at $ChromaDesktopBin"
    }
}

function Resolve-DesktopBin {
    if (Test-Path $ChromaDesktopBin) { return $ChromaDesktopBin }
    foreach ($desktopDir in @(
        (Join-Path $WorkspaceRoot "Chroma-Desktop"),
        (Join-Path $RepoDir "Chroma-Desktop"),
        (Join-Path $CliDir "..\Chroma-Desktop")
    )) {
        foreach ($candidate in @(
            (Join-Path $desktopDir "target/debug/chroma-desktop.exe"),
            (Join-Path $desktopDir "target/release/chroma-desktop.exe")
        )) {
            if (Test-Path $candidate) { return $candidate }
        }
    }
    $onPath = Get-Command chroma-desktop -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    return $null
}

# Global build plugins that ship inside the engine binary (chroma.json "plugins" may list them).
$BuildPlugins = @("chroma-mdx", "chroma-blog", "chroma-seo", "chroma-icons", "chroma-style")

# ── install ──────────────────────────────────────────────────────────────────
# `chroma multiple`: prebuilt in a CLI package (modules\chroma-multiple-<platform>.exe), compiled here in a checkout.
function Install-ChromaMultiple([string]$Platform) {
    $src = Join-Path $CliDir "modules/chroma-multiple-$Platform.exe"
    $crate = Join-Path $CliDir "modules/multiple"
    if (!(Test-Path -LiteralPath $src -PathType Leaf) -and (Test-Path -LiteralPath (Join-Path $crate "Cargo.toml") -PathType Leaf)) {
        Info "Compiling chroma multiple..."
        cargo build --release --locked --manifest-path (Join-Path $crate "Cargo.toml") --target-dir (Join-Path $crate "target")
        $src = Join-Path $crate "target/release/chroma-multiple.exe"
    }
    if (!(Test-Path -LiteralPath $src -PathType Leaf)) {
        Warn "chroma multiple is not included for $Platform; the other commands are not affected."
        return
    }
    New-Item -ItemType Directory -Force -Path $ChromaModules | Out-Null
    Copy-Item -Force -LiteralPath $src (Join-Path $ChromaModules "chroma-multiple.exe")
    Ok "chroma multiple ready"
}

function Install-Chroma {
    param([string[]]$Arguments)

    $noRebaseRoot = $Arguments -contains "--no-rebase-root"

    # Two ways to run this script: from a Chroma checkout (cli\chroma.ps1,
    # with Cargo.toml/src\ next to cli\ — can build and rebuild from source)
    # or from a standalone Chroma-CLI package (chroma.ps1 at the package
    # root, with a prebuilt pkg\ next to it and no Rust source at all).
    # A package with a missing runtime must not fall back to source installation.
    $standalone = (Test-Path -LiteralPath (Join-Path $CliDir 'pkg') -PathType Container) -or
        (Test-Path -LiteralPath (Join-Path $CliDir 'VERSION') -PathType Leaf) -or
        (Test-Path -LiteralPath (Join-Path $CliDir 'SHA256SUMS') -PathType Leaf)
    $monorepoMode = !$standalone -and (Test-Path -LiteralPath (Join-Path $RepoDir 'Cargo.toml') -PathType Leaf)
    if (!$standalone -and !$monorepoMode) {
        Fail 'Expected a Chroma checkout or an unpacked Windows package with pkg/.'
    }

    # Do not change an installation until the selected release has been checked.
    $engineArch = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
        'X64' { 'x64' }
        'Arm64' { 'arm64' }
        default { Fail "Unsupported engine architecture: $($_). Supported architectures are x64 and arm64." }
    }
    $engineName = "engine-windows-$engineArch.exe"
    $enginePrebuilt = Join-Path $CliDir "engine-server/$engineName"
    if (!(Test-Path -LiteralPath $enginePrebuilt -PathType Leaf)) {
        Fail "Prebuilt engine for Windows/$engineArch not found at $enginePrebuilt. This platform is not included in this CLI package."
    }
    if ($standalone) {
        foreach ($file in 'VERSION', 'pkg/chroma.js', 'pkg/chroma_bg.wasm', 'examples/static/chroma.json', 'SHA256SUMS') {
            if (!(Test-Path -LiteralPath (Join-Path $CliDir $file) -PathType Leaf)) { Fail "Incomplete CLI package: $file" }
        }
        $entries = Get-Content -LiteralPath (Join-Path $CliDir 'SHA256SUMS') -Encoding ASCII
        $artifacts = @("engine-server/$engineName")
        # Older universal archives contain chroma.sh and only list native engines.
        if (!(Test-Path -LiteralPath (Join-Path $CliDir 'chroma.sh') -PathType Leaf) -or
            ($entries -match '  pkg/chroma_bg\.wasm$')) {
            $artifacts += 'pkg/chroma_bg.wasm'
        }
        $multiple = "modules/chroma-multiple-windows-$engineArch.exe"
        if (Test-Path -LiteralPath (Join-Path $CliDir $multiple) -PathType Leaf) { $artifacts += $multiple }
        foreach ($file in $artifacts) {
            $hash = (Get-FileHash -LiteralPath (Join-Path $CliDir $file) -Algorithm SHA256).Hash
            if ($entries -notcontains "$hash  $file") { Fail "SHA-256 mismatch or missing checksum for $file." }
        }
    }

    # Refuse broad or unrelated destinations before creating or replacing anything.
    if (![IO.Path]::IsPathRooted($ChromaHome)) { Fail 'CHROMA_HOME must be an absolute path.' }
    try { $installTarget = [IO.Path]::GetFullPath($ChromaHome) }
    catch { Fail "CHROMA_HOME is not a valid path: $ChromaHome" }
    $homeTarget = [IO.Path]::GetFullPath($HOME)
    $rootTarget = [IO.Path]::GetPathRoot($installTarget)
    $installTarget = $installTarget.TrimEnd('\', '/')
    if ($installTarget -eq $homeTarget.TrimEnd('\', '/') -or $installTarget -eq $rootTarget.TrimEnd('\', '/')) {
        Fail "Refusing to use a drive root or the home directory as CHROMA_HOME."
    }
    if (Test-Path -LiteralPath $installTarget) {
        $existing = Get-Item -LiteralPath $installTarget -Force
        if ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) { Fail "Refusing to replace a symbolic link at CHROMA_HOME: $installTarget" }
        if (-not $existing.PSIsContainer) { Fail "CHROMA_HOME exists and is not a directory: $installTarget" }
        $marker = Test-Path -LiteralPath (Join-Path $installTarget '.chroma-install') -PathType Leaf
        $version = Test-Path -LiteralPath (Join-Path $installTarget 'VERSION') -PathType Leaf
        $engine = Test-Path -LiteralPath (Join-Path $installTarget 'bin/engine.exe') -PathType Leaf
        if (-not $marker -and -not ($version -and $engine)) { Fail "Refusing to replace a directory that is not a Chroma installation: $installTarget" }
    }

    $targetParent = Split-Path -Parent $installTarget
    [void][IO.Directory]::CreateDirectory($targetParent)
    $stageDir = Join-Path $targetParent ('.chroma-install-' + [guid]::NewGuid().ToString('N'))
    $backupDir = $null
    [void][IO.Directory]::CreateDirectory($stageDir)
    trap {
        $failure = $_
        if ($stageDir -and (Test-Path -LiteralPath $stageDir)) {
            Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        if ($backupDir -and (Test-Path -LiteralPath $backupDir) -and !(Test-Path -LiteralPath $installTarget)) {
            Move-Item -LiteralPath $backupDir -Destination $installTarget -ErrorAction SilentlyContinue
        }
        throw $failure
    }
    if ($noRebaseRoot -and (Test-Path -LiteralPath $installTarget -PathType Container)) {
        Copy-Item -Path (Join-Path $installTarget '*') -Destination $stageDir -Recurse -Force
    }
    $script:ChromaHome = $stageDir
    $script:ChromaBin = Join-Path $stageDir 'bin'
    $script:ChromaTemplates = Join-Path $stageDir 'templates'
    $script:ChromaPlugins = Join-Path $stageDir 'plugins'
    $script:ChromaEngineSrc = Join-Path $stageDir 'engine-src'
    $script:ChromaEngineBin = Join-Path $script:ChromaBin 'engine.exe'
    $script:ChromaDesktopBin = Join-Path $script:ChromaBin 'chroma-desktop.exe'
    $script:ChromaModules = Join-Path $stageDir 'modules'

    if ($monorepoMode -and (Test-Path $ChromaEngineSrc)) { Remove-Item -Recurse -Force $ChromaEngineSrc }
    New-Item -ItemType Directory -Force -Path (Join-Path $ChromaEngineSrc "pkg") | Out-Null

    if ($monorepoMode) {
        Info "Checking Rust..."
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            Info "Installing Rust (rustup)..."
            $rustupInit = Join-Path $env:TEMP "rustup-init.exe"
            Invoke-WebRequest -Uri "https://win.rustup.rs/x86_64" -OutFile $rustupInit
            & $rustupInit -y --default-toolchain stable
            $env:PATH = "$HOME\.cargo\bin;$env:PATH"
        } else {
            Ok "Rust already installed ($(rustc --version))"
        }

        Info "Checking wasm32-unknown-unknown target..."
        $targets = & rustup target list --installed 2>$null
        if (-not ($targets -match "wasm32-unknown-unknown")) {
            rustup target add wasm32-unknown-unknown
        }
        Ok "wasm32-unknown-unknown target ready"

        Info "Checking wasm-pack..."
        if (-not (Get-Command wasm-pack -ErrorAction SilentlyContinue)) {
            Info "Installing wasm-pack..."
            Invoke-Expression (Invoke-WebRequest -Uri "https://rustwasm.github.io/wasm-pack/installer/init.ps1" -UseBasicParsing).Content
        } else {
            Ok "wasm-pack already installed ($(wasm-pack --version))"
        }

        Info "Vendoring the engine source into $ChromaEngineSrc..."
        New-Item -ItemType Directory -Force -Path (Join-Path $ChromaEngineSrc "src") | Out-Null
        Copy-Item -Recurse -Force (Join-Path $RepoDir "src/*") (Join-Path $ChromaEngineSrc "src")
        Copy-Item -Force (Join-Path $RepoDir "Cargo.toml") (Join-Path $ChromaEngineSrc "Cargo.toml")
        Copy-Item -Force (Join-Path $RepoDir "build.sh") (Join-Path $ChromaEngineSrc "build.sh")
        $nativeBuild = Join-Path $RepoDir "build.ps1"
        if (Test-Path -LiteralPath $nativeBuild) { Copy-Item -LiteralPath $nativeBuild -Destination (Join-Path $ChromaEngineSrc "build.ps1") -Force }
        $lockPath = Join-Path $RepoDir "Cargo.lock"
        if (Test-Path $lockPath) { Copy-Item -Force $lockPath (Join-Path $ChromaEngineSrc "Cargo.lock") }

        $repoPkg = Join-Path $RepoDir "pkg"
        if (-not (Test-Path $repoPkg)) {
            Info "pkg/ not built yet. Building it with wasm-pack..."
            Push-Location $RepoDir
            wasm-pack build --target web
            Add-Content -Path (Join-Path $repoPkg "chroma.js") -Value "`nawait __wbg_init();"
            Pop-Location
        }
        Copy-Item -Recurse -Force (Join-Path $repoPkg "*") (Join-Path $ChromaEngineSrc "pkg")
        Ok "Engine source + compiled pkg ready at $ChromaEngineSrc"
    } else {
        Info "Installing the prebuilt engine into $ChromaEngineSrc..."
        Copy-Item -Recurse -Force (Join-Path $CliDir "pkg/*") (Join-Path $ChromaEngineSrc "pkg")
        Ok "Prebuilt engine ready at $ChromaEngineSrc (no Rust source shipped - dynamic apps' rebuildWasm is unavailable)"
    }

    Info "Installing the dev-server binary (engine)..."
    New-Item -ItemType Directory -Force -Path $ChromaBin | Out-Null
    Copy-Item -Force $enginePrebuilt $ChromaEngineBin
    Ok "engine.exe ready at $ChromaEngineBin"

    Install-ChromaMultiple "windows-$engineArch"

    $linterPrebuilt = Join-Path $CliDir "bin/chroma-lint.mjs"
    if (-not (Test-Path -LiteralPath $linterPrebuilt) -and $monorepoMode) {
        $linterPrebuilt = Join-Path $CliDir "../../Chroma-Linter/dist/chroma-lint-standalone.mjs"
    }
    if (Test-Path -LiteralPath $linterPrebuilt -PathType Leaf) {
        Copy-Item -Force $linterPrebuilt (Join-Path $ChromaBin "chroma-lint.mjs")
        Ok "Standalone linter ready at $(Join-Path $ChromaBin 'chroma-lint.mjs')"
    } else {
        Warn "Standalone linter bundle not found; chroma lint will be unavailable until the CLI package includes it."
    }

    Info "Copying templates..."
    if ($monorepoMode -and (Test-Path $ChromaTemplates)) { Remove-Item -Recurse -Force $ChromaTemplates }
    New-Item -ItemType Directory -Force -Path $ChromaTemplates | Out-Null
    Copy-Item -Recurse -Force (Join-Path $CliDir "examples/*") $ChromaTemplates
    Ok "Templates ready at $ChromaTemplates (static, dynamic, standard)"

    $legacyBundled = Join-Path $CliDir "legacy-libs/registry.json"
    if (Test-Path $legacyBundled) {
        $legacyDest = Join-Path $ChromaHome "legacy-libs"
        New-Item -ItemType Directory -Force -Path $legacyDest | Out-Null
        Copy-Item -Force $legacyBundled (Join-Path $legacyDest "registry.json")
        $legacySchema = Join-Path $CliDir "legacy-libs/registry.schema.json"
        if (Test-Path $legacySchema) {
            Copy-Item -Force $legacySchema (Join-Path $legacyDest "registry.schema.json")
        }
        $pluginsReg = Join-Path $CliDir "legacy-libs/plugins-registry.json"
        if (Test-Path $pluginsReg) {
            Copy-Item -Force $pluginsReg (Join-Path $legacyDest "plugins-registry.json")
        }
        $legacyVendor = Join-Path $CliDir "legacy-libs/vendor"
        if (Test-Path $legacyVendor) {
            New-Item -ItemType Directory -Force -Path (Join-Path $legacyDest "vendor") | Out-Null
            Copy-Item -Recurse -Force (Join-Path $legacyVendor "*") (Join-Path $legacyDest "vendor")
        }
        Ok "Legacy library registry installed at $legacyDest\registry.json"
    }

    if ($standalone) {
        # A release must never discover and build adjacent source projects.
        foreach ($folder in 'plugins', 'schemas') {
            $source = Join-Path $CliDir $folder
            if (Test-Path -LiteralPath $source -PathType Container) {
                $dest = Join-Path $ChromaHome $folder
                [void][IO.Directory]::CreateDirectory($dest)
                Copy-Item -Recurse -Force (Join-Path $source '*') $dest
            }
        }
        $desktop = Join-Path $CliDir 'desktop/chroma-desktop.exe'
        if (Test-Path -LiteralPath $desktop -PathType Leaf) { Copy-Item -LiteralPath $desktop -Destination $ChromaDesktopBin -Force }
    } else {
        Install-Plugins
        Install-Desktop
    }

    Info "Installing the 'chroma' command..."
    Copy-Item -Force $PSCommandPath (Join-Path $ChromaBin "chroma.ps1")
    $shimPath = Join-Path $ChromaBin "chroma.cmd"
    $shimContent = "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0chroma.ps1`" %*"
    Set-Content -Path $shimPath -Value $shimContent -Encoding ASCII
    Ok "chroma installed at $ChromaBin (chroma.ps1 + chroma.cmd shim)"

    Install-VersionFile

    Set-Content -LiteralPath (Join-Path $ChromaHome '.chroma-install') -Value 'Chroma' -Encoding ASCII
    if (Test-Path -LiteralPath $installTarget) {
        $backupDir = Join-Path $targetParent ('.chroma-backup-' + [guid]::NewGuid().ToString('N'))
        Move-Item -LiteralPath $installTarget -Destination $backupDir
    }
    try {
        Move-Item -LiteralPath $stageDir -Destination $installTarget
    } catch {
        if ($backupDir -and (Test-Path -LiteralPath $backupDir) -and !(Test-Path -LiteralPath $installTarget)) {
            Move-Item -LiteralPath $backupDir -Destination $installTarget
        }
        throw
    }
    $script:ChromaHome = $installTarget
    $script:ChromaBin = Join-Path $installTarget 'bin'
    $shimPath = Join-Path $script:ChromaBin 'chroma.cmd'
    $script:ChromaTemplates = Join-Path $installTarget 'templates'
    $script:ChromaPlugins = Join-Path $installTarget 'plugins'
    $script:ChromaEngineSrc = Join-Path $installTarget 'engine-src'
    $script:ChromaEngineBin = Join-Path $script:ChromaBin 'engine.exe'
    $script:ChromaDesktopBin = Join-Path $script:ChromaBin 'chroma-desktop.exe'
    $script:ChromaModules = Join-Path $installTarget 'modules'
    if ($Arguments -notcontains "--no-path") {
        [Environment]::SetEnvironmentVariable('CHROMA_HOME', $installTarget, 'User')
        Add-ChromaToPath
    }

    if ($backupDir -and (Test-Path -LiteralPath $backupDir)) {
        Remove-Item -LiteralPath $backupDir -Recurse -Force
    }

    Write-Host ""
    Ok "Chroma environment ready ($(Get-ChromaVersionString))."
    if ($Arguments -contains "--no-path") {
        Write-Host "  Run the installed command at $shimPath"
    } else {
        Write-Host "  Open a new terminal and try:"
        Write-Host "    chroma new my-app --template static"
        Write-Host "    cd my-app; chroma dev"
    }
}

function Add-ChromaToPath {
    $currentPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($currentPath -and ($currentPath -split ';')[0] -eq $ChromaBin) {
        Ok "PATH already includes $ChromaBin"
        return
    }
    # Switching back to an earlier location must select its shim first.
    $remaining = ($currentPath -split ';' | Where-Object { $_ -ne $ChromaBin }) -join ';'
    $newPath = if ($remaining) { "$ChromaBin;$remaining" } else { $ChromaBin }
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    $env:PATH = "$ChromaBin;$env:PATH"
    Warn "Added $ChromaBin to the user PATH — open a new terminal for it to take effect everywhere."
}

# ── new ──────────────────────────────────────────────────────────────────────

# ── preview / serve (production-like static preview) ──────────────────────────
# `chroma serve` is the older name of `chroma preview` and stays as an alias.
function Invoke-ChromaPreview {
    param([string[]]$Arguments)

    if (-not (Test-Path "chroma.json")) {
        Fail "chroma.json not found in the current directory. Run this inside an app created with 'chroma new'."
    }
    if (-not (Test-Path $ChromaEngineBin)) {
        Fail "engine binary not found at $ChromaEngineBin. Run 'chroma install'."
    }

    $engineArgs = @("preview")
    for ($i = 0; $i -lt $Arguments.Count; $i++) {
        $arg = $Arguments[$i]
        if ($arg -eq "--port" -or $arg -eq "--dir" -or $arg -eq "--host") {
            if ($i + 1 -ge $Arguments.Count) { Fail "$arg needs a value" }
            $engineArgs += @($arg, $Arguments[$i + 1])
            $i++
        } elseif ($arg -match '^--(port|dir|host)=(.*)$') {
            $engineArgs += @("--$($Matches[1])", $Matches[2])
        } elseif ($arg -in @("--static", "--no-desktop", "--no-hot-reload", "--no-reload", "--hot-reload", "--reload")) {
            continue
        } else {
            Fail "Unknown option for 'chroma preview': $arg (use --port <n>, --dir <path> or --host <ip>)"
        }
    }

    $env:CHROMA_DEV_RELOAD = "0"
    & $ChromaEngineBin @engineArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

function Invoke-ChromaServe {
    param([string[]]$Arguments)
    Invoke-ChromaPreview -Arguments $Arguments
}

# ── dev ──────────────────────────────────────────────────────────────────────
# Both templates are served the same way in development: they're ES modules
# the browser already understands without transforms. build is where
# static/dynamic actually diverge (plain minification vs. bundle + wasm).
# Serving uses the engine binary installed at $ChromaBin — nothing is
# vendored into the project for this, having the CLI installed is enough.
function Invoke-ChromaDev {
    param([string[]]$Arguments)

    if (-not (Test-Path "chroma.json")) {
        Fail "chroma.json not found in the current directory. Run this inside an app created with 'chroma new'."
    }
    if (-not (Test-Path $ChromaEngineBin)) {
        Fail "engine binary not found at $ChromaEngineBin. Run 'chroma install'."
    }

    if ($Arguments -contains "--static") {
        $filtered = $Arguments | Where-Object { $_ -ne "--static" }
        Invoke-ChromaPreview -Arguments $filtered
        return
    }

    $cfg = Get-Content -Raw "chroma.json" | ConvertFrom-Json
    $port = if ($cfg.dev.port) { $cfg.dev.port } else { 4173 }
    $noDesktop = $false

    for ($i = 0; $i -lt $Arguments.Count; $i++) {
        if ($Arguments[$i] -eq "--port") {
            $port = $Arguments[$i + 1]
            $i++
        } elseif ($Arguments[$i] -match '^--port=(.*)$') {
            $port = $Matches[1]
        } elseif ($Arguments[$i] -eq "--no-desktop") {
            $noDesktop = $true
        } elseif ($Arguments[$i] -in @("--no-hot-reload", "--no-reload")) {
            $env:CHROMA_DEV_RELOAD = "0"
        } elseif ($Arguments[$i] -in @("--hot-reload", "--reload")) {
            $env:CHROMA_DEV_RELOAD = "1"
        }
    }

    $useDesktop = ($cfg.mode -eq "dynamic") -and ($cfg.dev.desktop -eq $true) -and (-not $noDesktop)
    if ($useDesktop) {
        Launch-DevWithDesktop -Port $port -Cfg $cfg
        return
    }

    $reloadArg = if (Test-ChromaDevReloadEnabled) { "--reload" } else { "--no-reload" }
    & $ChromaEngineBin dev --port $port --dir . $reloadArg
}

function Test-ChromaDevReloadEnabled {
    if (Test-Path "chroma.json") {
        $cfg = Get-Content -Raw "chroma.json" | ConvertFrom-Json
        if ($null -ne $cfg.dev -and $null -ne $cfg.dev.hotReload) {
            if ($cfg.dev.hotReload -eq $false) { return $false }
            if ($cfg.dev.hotReload -eq $true) { return $true }
        }
    }
    $envVal = $env:CHROMA_DEV_RELOAD
    if ($null -eq $envVal) { return $true }
    if ($envVal -in @("0", "false", "FALSE", "no", "NO")) { return $false }
    return $true
}

function Add-QueryParam {
    param([string]$Url, [string]$Key, [string]$Value)
    if ($Url -match '\?') { return "${Url}&${Key}=${Value}" }
    return "${Url}?${Key}=${Value}"
}

function Launch-DevWithDesktop {
    param([string]$Port, $Cfg)

    $entry = if ($Cfg.entry) { $Cfg.entry } else { "index.html" }
    $name = if ($Cfg.name) { $Cfg.name } else { "Chroma app" }
    $url = "http://127.0.0.1:${Port}/${entry}"
    $url = Add-QueryParam -Url $url -Key "chroma_no_reload" -Value "1"

    $desktopBin = Resolve-DesktopBin
    if (-not $desktopBin) {
        Fail "chroma-desktop not found. Run 'chroma install' from a full workspace checkout, or pass --no-desktop."
    }

    Info "Starting dev server on port $Port (hot-reload disabled for Desktop)..."
    $env:CHROMA_DEV_RELOAD = "0"
    $engine = Start-Process -FilePath $ChromaEngineBin -ArgumentList @("dev", "--port", $Port, "--dir", ".", "--no-reload") -PassThru -WindowStyle Hidden

    try {
        Start-Sleep -Milliseconds 400
        Info "Opening Chroma Desktop in develop mode..."
        & $desktopBin --develop --url $url --title $name
    } finally {
        if ($engine -and -not $engine.HasExited) {
            Stop-Process -Id $engine.Id -Force -ErrorAction SilentlyContinue
        }
    }
}

# ── build ────────────────────────────────────────────────────────────────────
# The whole build (bundle, minify, HTML, assets, build plugins, zip) is done by
# the engine binary: no Node, no npm, no esbuild.
function Invoke-ChromaBuild {
    param([string[]]$Arguments)
    if (-not (Test-Path "chroma.json")) { Fail "chroma.json not found in the current directory." }
    if (-not (Test-Path $ChromaEngineBin)) {
        Fail "engine binary not found at $ChromaEngineBin. Run 'chroma install'."
    }
    $env:CHROMA_HOME = $ChromaHome
    & $ChromaEngineBin build @Arguments
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

# The project commands live in the engine binary (the same code on Windows, Linux and macOS); this script only finds it.
function Invoke-EngineProjectCommand {
    param([string]$Command, [string[]]$Arguments)
    if (-not (Test-Path $ChromaEngineBin)) {
        Fail "engine binary not found at $ChromaEngineBin. Run 'chroma install'."
    }
    $env:CHROMA_HOME = $ChromaHome
    # Windows PowerShell 5.1 treats redirected native stderr as an error record.
    # Preserve the engine's diagnostic stream and use its actual exit status.
    $ErrorActionPreference = 'Continue'
    & $ChromaEngineBin $Command @Arguments
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
function New-ChromaApp { param([string[]]$Arguments) Invoke-EngineProjectCommand "new" $Arguments }
function Invoke-ChromaRecreate { param([string[]]$Arguments) Invoke-EngineProjectCommand "recreate" $Arguments }
function Invoke-ChromaValidate { param([string[]]$Arguments) Invoke-EngineProjectCommand "validate" $Arguments }

function Invoke-ChromaAdd {
    param([string[]]$Arguments)
    if (-not (Test-Path $ChromaEngineBin)) {
        Fail "engine binary not found at $ChromaEngineBin. Run 'chroma install'."
    }
    $env:CHROMA_HOME = $ChromaHome
    & $ChromaEngineBin add @Arguments
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

function Invoke-ChromaTest {
    param([string[]]$Arguments)
    if (-not (Test-Path $ChromaEngineBin)) {
        Fail "engine binary not found at $ChromaEngineBin. Run 'chroma install'."
    }
    $env:CHROMA_HOME = $ChromaHome
    & $ChromaEngineBin test @Arguments
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

function Invoke-ChromaFs {
    param([string[]]$Arguments)

    $sub = if ($Arguments.Count -gt 0) { $Arguments[0] } else { "" }
    switch ($sub) {
        "init" { Invoke-ChromaFsInit }
        "link" { Fail "'chroma fs link' was removed: Chroma projects have no npm. Use the chroma-fs plugin (plugins/chroma-fs, copied by 'chroma new')." }
        default { Fail "Usage: chroma fs init" }
    }
}

function Invoke-ChromaFsInit {
    if (-not (Test-Path "chroma.json")) {
        Fail "chroma.json not found in the current directory."
    }
    if (Test-Path "chroma-fs.json") {
        Fail "chroma-fs.json already exists."
    }

    $cfg = Get-Content -Raw "chroma.json" | ConvertFrom-Json
    if ($cfg.mode -eq "dynamic") {
        @'
{
  "storage": {
    "backend": "filesystem",
    "basePath": "./data"
  }
}
'@ | Set-Content -Path "chroma-fs.json" -Encoding UTF8
        Ok "Created chroma-fs.json (backend: filesystem)"
    } else {
        @'
{
  "storage": {
    "backend": "indexeddb",
    "indexedDb": {
      "dbName": "chroma-fs",
      "storeName": "files"
    }
  }
}
'@ | Set-Content -Path "chroma-fs.json" -Encoding UTF8
        Ok "Created chroma-fs.json (backend: indexeddb)"
    }
}

function Invoke-ChromaLint {
    param([string[]]$Arguments)

    $node = Get-Command node -CommandType Application -ErrorAction SilentlyContinue
    if (-not $node) { Fail "chroma lint requires Node.js 20 or newer on PATH." }
    $major = & $node.Source -p "Number(process.versions.node.split('.')[0])"
    if ($LASTEXITCODE -ne 0 -or [int]$major -lt 20) { Fail "chroma lint requires Node.js 20 or newer." }

    $bundle = Join-Path $ChromaBin "chroma-lint.mjs"
    if (-not (Test-Path -LiteralPath $bundle -PathType Leaf)) {
        Fail "Standalone linter missing at $bundle. Reinstall a CLI package that includes chroma-lint.mjs."
    }
    & $node.Source $bundle @Arguments
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

# ── recreate ─────────────────────────────────────────────────────────────────
# Restores the Chroma files a project is missing (pkg/, chroma.json, jsconfig.json, chroma-fs.json and the runtime
# plugins listed in chroma.json) from the installed templates. It ONLY adds what is absent: it never overwrites an
# existing file and never deletes anything, so project source is left exactly as it is.

# ── multiple ─────────────────────────────────────────────────────────────────
# The commands for Chroma-Multiple apps are a separate program of this CLI (cli\modules\multiple). It lives in
# $ChromaHome\modules, outside PATH, and refuses to run without CHROMA_CLI.
function Invoke-ChromaMultiple([string[]]$Arguments) {
    $bin = Join-Path $ChromaModules "chroma-multiple.exe"
    if (!(Test-Path -LiteralPath $bin -PathType Leaf)) { Fail "chroma multiple is not installed at $bin. Run 'chroma install'." }
    $env:CHROMA_CLI = Get-ChromaVersionRaw
    & $bin @Arguments
    exit $LASTEXITCODE
}

# ── dispatch ─────────────────────────────────────────────────────────────────
switch ($Command) {
    { $_ -in @("install", "new", "init", "recreate", "dev", "preview", "serve", "build", "validate", "lint", "add", "test", "fs") } { Show-ChromaStartup }
}

switch ($Command) {
    "install" { Install-Chroma -Arguments $Rest }
    "new"     { New-ChromaApp -Arguments $Rest }
    "init"    { New-ChromaApp -Arguments $Rest }
    "recreate" { Invoke-ChromaRecreate -Arguments $Rest }
    "dev"     { Invoke-ChromaDev -Arguments $Rest }
    "preview" { Invoke-ChromaPreview -Arguments $Rest }
    "serve"   { Invoke-ChromaServe -Arguments $Rest }
    "build"   { Invoke-ChromaBuild -Arguments $Rest }
    "lint"    { Invoke-ChromaLint -Arguments $Rest }
    "validate" { Invoke-ChromaValidate -Arguments $Rest }
    "add"     { Invoke-ChromaAdd -Arguments $Rest }
    "test"    { Invoke-ChromaTest -Arguments $Rest }
    "fs"      { Invoke-ChromaFs -Arguments $Rest }
    "multiple" { Invoke-ChromaMultiple -Arguments $Rest }
    "help"    { Show-Usage }
    "--help"  { Show-Usage }
    "-h"      { Show-Usage }
    "--version" { Show-ChromaVersion }
    "-v"        { Show-ChromaVersion }
    default {
        Err "Unknown command: $Command"
        Write-Host ""
        Show-Usage
        exit 1
    }
}
