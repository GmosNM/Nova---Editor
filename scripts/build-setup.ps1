[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$ExePath = "",
    [string]$OutputDir = ""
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

$sourceHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
$setupHash = (Get-FileHash -LiteralPath $setupPath -Algorithm SHA256).Hash
if ($sourceHash -ne $setupHash) {
    throw "NovaSetup.exe does not match the source executable"
}

Write-Host "Built $setupPath ($Version)"
