[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$ExePath = "",
    [string]$OutputDir = "",
    [ValidateSet("perUser", "perMachine", "both")]
    [string]$Scope = "both",
    [string]$WixPath = "",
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
if ($Version -notmatch '^(?<core>\d+\.\d+\.\d+)(?:[-+][0-9A-Za-z.-]+)?$') {
    throw "Invalid release version '$Version'"
}
$msiVersion = $Matches['core']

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

$wxs = Join-Path $repoRoot "packaging\wix\Nova.wxs"
if (-not (Test-Path -LiteralPath $wxs -PathType Leaf)) {
    throw "WiX source not found: $wxs"
}

if ([string]::IsNullOrWhiteSpace($WixPath)) {
    $wixCommand = Get-Command wix -ErrorAction SilentlyContinue
    if (-not $wixCommand) {
        throw "WiX v4+ CLI ('wix') was not found. Install WiX Toolset v4/v5 or pass -WixPath."
    }
    $WixPath = $wixCommand.Source
}
if (-not (Test-Path -LiteralPath $WixPath -PathType Leaf)) {
    throw "WiX CLI not found: $WixPath"
}

$nodeExe = Resolve-NovaNodeExecutable -NodePath $NodePath
$bundledNode = "1"

$scopes = switch ($Scope) {
    "perUser" { @("perUser") }
    "perMachine" { @("perMachine") }
    default { @("perUser", "perMachine") }
}

$artifacts = @()
foreach ($currentScope in $scopes) {
    $regRoot = if ($currentScope -eq "perUser") { "HKCU" } else { "HKLM" }
    $output = Join-Path $outputFull "Nova-$Version-x64-$currentScope.msi"
    if (Test-Path -LiteralPath $output) {
        Remove-Item -LiteralPath $output -Force
    }
    Write-Host "Building $currentScope installer -> $output"
    $wixArgs = @(
        "build", $wxs,
        "-arch", "x64",
        "-d", "Version=$msiVersion",
        "-d", "ExePath=$exe",
        "-d", "Scope=$currentScope",
        "-d", "RegRoot=$regRoot",
        "-d", "BundledNode=$bundledNode"
    )
    $wixArgs += @("-d", "NodeExe=$nodeExe")
    $wixArgs += @("-o", $output)
    & $WixPath @wixArgs
    if ($LASTEXITCODE -ne 0) {
        throw "WiX build failed for scope $currentScope (exit code $LASTEXITCODE)"
    }
    if (-not (Test-Path -LiteralPath $output -PathType Leaf)) {
        throw "WiX reported success but did not produce $output"
    }
    $artifacts += $output
}

$artifacts | ForEach-Object { Write-Host "Built $_" }
Write-Host "Bundled Node.js runtime: $nodeExe"
