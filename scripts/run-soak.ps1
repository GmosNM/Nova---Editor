[CmdletBinding()]
param(
    [int]$Seconds = 7200,
    [int]$Iterations = 1,
    [string]$Filter = "soak_",
    [switch]$DebugBuild,
    [string]$CargoHome = "",
    [string]$TargetDir = ""
)

$ErrorActionPreference = "Stop"

if ($Seconds -lt 1) {
    throw "Seconds must be at least 1"
}
if ($Iterations -lt 1) {
    throw "Iterations must be at least 1"
}
if ([string]::IsNullOrWhiteSpace($Filter)) {
    throw "Filter must not be empty"
}

$cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargoCommand) {
    throw "cargo was not found in PATH"
}

$previousSeconds = $env:NOVA_SOAK_SECONDS
$previousIterations = $env:NOVA_SOAK_ITERATIONS
$previousTargetDir = $env:CARGO_TARGET_DIR
$previousCargoHome = $env:CARGO_HOME
try {
    if ($CargoHome) {
        $env:CARGO_HOME = $CargoHome
    }
    if ($TargetDir) {
        $env:CARGO_TARGET_DIR = $TargetDir
    }
    $env:NOVA_SOAK_SECONDS = [string]$Seconds
    $env:NOVA_SOAK_ITERATIONS = [string]$Iterations

    $cargoArgs = @("test")
    if (-not $DebugBuild) {
        $cargoArgs += "--release"
    }
    $cargoArgs += @($Filter, "--", "--ignored", "--nocapture", "--test-threads=1")

    Write-Host "Running Nova soak tests: filter='$Filter', seconds=$Seconds, iterations=$Iterations, profile=$(if ($DebugBuild) { 'debug' } else { 'release' })"
    & $cargoCommand.Source @cargoArgs
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        throw "Soak tests failed with exit code $code"
    }
} finally {
    $env:NOVA_SOAK_SECONDS = $previousSeconds
    $env:NOVA_SOAK_ITERATIONS = $previousIterations
    $env:CARGO_TARGET_DIR = $previousTargetDir
    $env:CARGO_HOME = $previousCargoHome
}
