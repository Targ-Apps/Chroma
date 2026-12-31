#requires -Version 5.1
# Build a Windows-only archive in a new output directory. End users only need the ZIP.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Engine,
    [Parameter(Mandatory)] [string]$OutputDirectory,
    [string]$Runtime = (Join-Path $PSScriptRoot '..\..\pkg'),
    [string]$Schemas,
    [string]$Multiple,
    [ValidateSet('x64', 'arm64')] [string]$Architecture = 'x64'
)
$ErrorActionPreference = 'Stop'
$repo = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..\..')).FullName
$version = [IO.File]::ReadAllText("$repo\VERSION").Trim()
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid Chroma VERSION.' }
$runtimeDir = (Get-Item -LiteralPath $Runtime).FullName
$runtimeVersion = (Get-Content -Raw -LiteralPath "$runtimeDir\package.json" | ConvertFrom-Json).version
if ($runtimeVersion -ne $version) { throw "Build pkg/ for Chroma $version before packaging." }
$binary = (Get-Item -LiteralPath $Engine).FullName
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($binary))
try {
    if ($reader.ReadUInt16() -ne 0x5A4D) { throw 'Expected a Windows executable.' }
    $reader.BaseStream.Position = 0x3c
    $reader.BaseStream.Position = $reader.ReadUInt32()
    $machine = @{ x64 = 0x8664; arm64 = 0xAA64 }
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $machine[$Architecture]) {
        throw "Expected a Windows $Architecture engine."
    }
} finally { $reader.Dispose() }

$engineName = "engine-server/engine-windows-$Architecture.exe"
$files = [ordered]@{
    'VERSION' = "$repo\VERSION"
    'LICENSE' = "$repo\LICENSE"
    'chroma.ps1' = "$repo\cli\chroma.ps1"
}
$files[$engineName] = $binary
$signed = @($engineName, 'pkg/chroma_bg.wasm')
if ($Multiple) {
    $multipleName = "modules/chroma-multiple-windows-$Architecture.exe"
    $files[$multipleName] = (Get-Item -LiteralPath $Multiple).FullName
    $signed += $multipleName
}
foreach ($name in 'chroma.js', 'chroma.d.ts', 'chroma_bg.wasm', 'chroma_bg.wasm.d.ts', 'package.json') {
    $files["pkg/$name"] = Join-Path $runtimeDir $name
}
# Use tracked payloads only. Do not ship local projects, caches or unrelated engines.
$assets = git -C $repo ls-files -- cli/examples cli/plugins cli/legacy-libs
if ($LASTEXITCODE -or $assets -notcontains 'cli/examples/static/chroma.json') {
    throw 'Expected the Chroma repository and its tracked CLI templates.'
}
foreach ($file in $assets) { $files[$file.Substring(4)] = Join-Path $repo $file }
if ($Schemas) {
    $catalog = Join-Path $Schemas 'chroma'
    if (!(Test-Path -LiteralPath "$catalog\chroma.schema.json" -PathType Leaf)) {
        throw 'Expected a local schemas/chroma/chroma.schema.json catalog.'
    }
    foreach ($file in Get-ChildItem -LiteralPath $catalog -File -Filter '*.schema.json') {
        $files["schemas/chroma/$($file.Name)"] = $file.FullName
    }
}
foreach ($file in $files.Values) {
    $item = Get-Item -LiteralPath $file -Force
    if ($item.PSIsContainer -or $item.Attributes -band [IO.FileAttributes]::ReparsePoint -or !$item.Length) {
        throw "Missing or invalid package file: $file"
    }
}
$hashes = foreach ($key in $signed) {
    $digest = (Get-FileHash -LiteralPath $files[$key] -Algorithm SHA256).Hash.ToLowerInvariant()
    "$digest  $key"
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$out = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
$name = "Chroma-CLI-$version-windows-$Architecture.zip"
$path = Join-Path $out $name
$zip = [IO.Compression.ZipFile]::Open($path, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($key in $files.Keys) {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $files[$key], $key)
    }
    $writer = [IO.StreamWriter]::new($zip.CreateEntry('SHA256SUMS').Open(), [Text.Encoding]::ASCII)
    try { foreach ($line in $hashes) { $writer.Write($line + [char]10) } }
    finally { $writer.Dispose() }
} finally { $zip.Dispose() }

$sha = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$out\SHA256SUMS", "$sha  $name" + [char]10, [Text.Encoding]::ASCII)
"Created $name ($sha)"
