[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$ExePath = "",
    [string]$OutputDir = "",
    [string]$NodePath = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

function Read-CargoVersion {
    param([string]$ManifestPath)
    $text = Get-Content -LiteralPath $ManifestPath -Raw
    $match = [regex]::Match($text, '(?m)^\s*version\s*=\s*"([^"]+)"')
    if (-not $match.Success) {
        throw "Could not read package version from $ManifestPath"
    }
    return $match.Groups[1].Value
}

if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = Read-CargoVersion (Join-Path $repoRoot "Cargo.toml")
}
if ($Version -notmatch '^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$') {
    throw "Invalid release version '$Version'"
}

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $ExePath = Join-Path $repoRoot "target\release\Nova.exe"
}
$exe = (Resolve-Path -LiteralPath $ExePath).Path
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Nova executable not found: $exe"
}

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot "dist"
}
$outputFull = [System.IO.Path]::GetFullPath($OutputDir)
New-Item -ItemType Directory -Path $outputFull -Force | Out-Null

$readme = Join-Path $repoRoot "packaging\portable\README.txt"
if (-not (Test-Path -LiteralPath $readme -PathType Leaf)) {
    throw "Portable README not found: $readme"
}

$nodeExe = $null
if (-not [string]::IsNullOrWhiteSpace($NodePath)) {
    $resolvedNode = (Resolve-Path -LiteralPath $NodePath).Path
    if (Test-Path -LiteralPath $resolvedNode -PathType Container) {
        $resolvedNode = Join-Path $resolvedNode "node.exe"
    }
    if (-not (Test-Path -LiteralPath $resolvedNode -PathType Leaf)) {
        throw "Node executable not found: $resolvedNode"
    }
    $nodeExe = $resolvedNode
}

$stageName = "Nova-$Version-x64-portable"
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("nova-portable-" + [guid]::NewGuid().ToString("N"))
$stageRoot = Join-Path $stage $stageName
$zipPath = Join-Path $outputFull "Nova-$Version-x64-portable.zip"
$standalonePath = Join-Path $outputFull "Nova-$Version-x64.exe"

try {
    New-Item -ItemType Directory -Path $stageRoot -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stageRoot "Nova.exe")
    Copy-Item -LiteralPath $readme -Destination (Join-Path $stageRoot "README.txt")
    if ($nodeExe) {
        $nodeDir = Join-Path $stageRoot "node"
        New-Item -ItemType Directory -Path $nodeDir -Force | Out-Null
        Copy-Item -LiteralPath $nodeExe -Destination (Join-Path $nodeDir "node.exe")
    }
    $marker = "Nova portable build $Version`r`nRemove this file to use the standard per-user data directory.`r`n"
    [System.IO.File]::WriteAllText(
        (Join-Path $stageRoot "Nova.portable"),
        $marker,
        (New-Object System.Text.UTF8Encoding($false))
    )

    if (Test-Path -LiteralPath $zipPath) {
        Remove-Item -LiteralPath $zipPath -Force
    }
    Compress-Archive -Path (Join-Path $stageRoot "*") -DestinationPath $zipPath -CompressionLevel Optimal
    if (-not (Test-Path -LiteralPath $zipPath -PathType Leaf)) {
        throw "Portable ZIP was not created: $zipPath"
    }

    if (Test-Path -LiteralPath $standalonePath) {
        Remove-Item -LiteralPath $standalonePath -Force
    }
    Copy-Item -LiteralPath $exe -Destination $standalonePath

    Write-Host "Built $zipPath"
    Write-Host "Built $standalonePath"
    if (-not $nodeExe) {
        Write-Host "No Node.js runtime bundled; pass -NodePath <node.exe> to include node\node.exe (standalone exe always uses system Node.js or NOVA_NODE)."
    }
} finally {
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    }
}
