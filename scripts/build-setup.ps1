[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$ExePath = "",
    [string]$OutputDir = "",
    [string]$NodePath = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "node-bundle.ps1")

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
if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
    throw "Nova executable not found: $ExePath"
}
$exe = (Resolve-Path -LiteralPath $ExePath).Path

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot "dist"
}
$outputFull = [System.IO.Path]::GetFullPath($OutputDir)
New-Item -ItemType Directory -Path $outputFull -Force | Out-Null

$setupPath = Join-Path $outputFull "NovaSetup.exe"
if (Test-Path -LiteralPath $setupPath) {
    Remove-Item -LiteralPath $setupPath -Force
}
Copy-Item -LiteralPath $exe -Destination $setupPath
$nodeExe = Resolve-NovaNodeExecutable -NodePath $NodePath
$payload = Add-NovaNodePayload -ExePath $setupPath -NodeExePath $nodeExe
if ((Get-Item -LiteralPath $setupPath).Length -le (Get-Item -LiteralPath $exe).Length) {
    throw "NovaSetup.exe does not contain the bundled Node.js payload"
}

Write-Host "Built $setupPath ($Version; embedded Node.js: $($payload.OriginalBytes) bytes, $($payload.CompressedBytes) compressed)"
